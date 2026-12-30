//! The blocking work a job may wait for on Core's own side, a closed list
//! (ADR 0007, "The rewrite", "How a feature's control flow is written"), whose
//! `works!` declares each kind once, in one of two groups. Core's shell does it.
//!
//! - **Local** work sends no program a message, so none can hold it. It is an
//!   [`Effect::Work`], answered as it is applied.
//! - **Held** work can wait for another program for as long as that one hangs, as a read
//!   of the clipboard does. It is a [`ShellAct::Work`], answered once, by the
//!   [`Posted::Worked`](crate::Posted::Worked) of its number.

use std::fmt;
use std::marker::PhantomData;

use serde::{Deserialize, Serialize};
use verbatim_model::{TraceId, WindowHandle};
use verbatim_protocol::peer::window::WindowFacts;
use verbatim_protocol::peer::{Program, ProgramOf, RequestNumber};

use super::failure::WorkFailed;
use super::reducer::{Effect, ShellAct};

/// Work a job waits for with [`Cx::blocking`](crate::Cx::blocking).
pub trait Blocking: Sized + Send + 'static {
    /// What it answers.
    type Done: Send + 'static;

    /// What Core has its shell do for it, as `number`, for the job of `trace`.
    fn asked(self, number: RequestNumber, trace: TraceId) -> Effect;

    /// Its answer; `None` when `done` is another work's.
    fn done(done: WorkDone) -> Option<Self::Done>;
}

/// Local work, which the shell answers by a [`WorkAnswer`].
pub trait LocalWork: Blocking {
    /// Its answer as the shell gives it.
    fn answer(done: Self::Done) -> WorkDone;
}

/// Local work Core asks of its shell: its number, and the work.
#[derive(Debug)]
pub struct Work {
    number: RequestNumber,
    asked: Asked,
    trace: TraceId,
}

impl Work {
    /// The work `asks` makes with its one answer, of number `number`, which the job
    /// of trace `trace` waits for.
    fn new<W>(
        (number, trace): (RequestNumber, TraceId),
        asks: impl FnOnce(WorkAnswer<W>) -> Asked,
    ) -> Self {
        let kind = PhantomData;
        Self {
            number,
            asked: asks(WorkAnswer { number, kind }),
            trace,
        }
    }

    /// Its number, which its answer names.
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
    pub const fn asked(&self) -> &Asked {
        &self.asked
    }

    /// The work with the one answer its kind takes, so that no work is
    /// answered with another's.
    #[must_use]
    pub fn ask(self) -> Asked {
        self.asked
    }
}

/// The one answer of a local work of kind `W`: only Core makes it, from the
/// work, so the shell answers each work with its own kind's answer and its
/// own number.
pub struct WorkAnswer<W> {
    number: RequestNumber,
    kind: PhantomData<fn() -> W>,
}

impl<W> fmt::Debug for WorkAnswer<W> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("WorkAnswer").field(&self.number).finish()
    }
}

impl<W: LocalWork> WorkAnswer<W> {
    /// The work was done, giving `done`.
    #[must_use]
    pub fn done(self, done: W::Done) -> WorkAnswered {
        WorkAnswered::new(self.number, Ok(W::answer(done)))
    }

    /// The work failed.
    #[must_use]
    pub fn failed(self) -> WorkAnswered {
        WorkAnswered::new(self.number, Err(WorkFailed::Failed))
    }
}

/// A local work's answer, as [`WorkAnswer`] made it, or a held one's as it was posted:
/// its number, and what it gave or why it gave nothing.
#[derive(Clone, Debug)]
pub struct WorkAnswered {
    number: RequestNumber,
    done: Result<WorkDone, WorkFailed>,
}

impl WorkAnswered {
    /// The answer as it was made: by [`WorkAnswer`], of what was posted, or in a test
    /// by hand.
    pub(crate) const fn new(number: RequestNumber, done: Result<WorkDone, WorkFailed>) -> Self {
        Self { number, done }
    }

    /// Its work's number, and what the work gave or why it gave nothing.
    pub(crate) fn into_parts(self) -> (RequestNumber, Result<WorkDone, WorkFailed>) {
        (self.number, self.done)
    }
}

/// Held work Core asks of its shell. Its line is its number and the work.
#[derive(Debug, Serialize)]
pub struct HeldWork {
    request: RequestNumber,
    /// Its job's, whose line the turn that asks it has already.
    #[serde(skip)]
    trace: TraceId,
    work: Held,
}

impl HeldWork {
    /// The trace of the job that waits for it.
    #[must_use]
    pub const fn trace(&self) -> TraceId {
        self.trace
    }

    /// The act it makes on Windows, as its row says.
    #[cfg(test)]
    pub(crate) const fn act(&self) -> Option<verbatim_model::act::Act> {
        self.work.act()
    }

    /// `work` as `request`, which no job waits for, for a test of a shell or of a
    /// replay.
    #[cfg(any(test, feature = "sim"))]
    #[must_use]
    pub const fn fixture(request: RequestNumber, work: Held) -> Self {
        let trace = verbatim_protocol::peer::fixtures::TRACE;
        Self {
            request,
            trace,
            work,
        }
    }

    /// Its number, by which it is answered; its job's trace; and the work.
    #[must_use]
    pub fn into_parts(self) -> (RequestNumber, TraceId, Held) {
        (self.request, self.trace, self.work)
    }
}

/// The clipboard's text, as much of it as is said (`globalCommands.py` 4101 to 4128).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ClipboardText {
    /// There is none, or white space alone.
    Blank,
    /// The whole of it, shorter than the read's limit.
    Whole(String),
    /// It is of this many characters, no fewer than the read's limit.
    Long(usize),
}

impl ClipboardText {
    /// What is said of `text`, none where the clipboard holds none, by a read whose
    /// limit is `limit` characters: Python's, one for each code point.
    #[must_use]
    pub fn of(text: Option<String>, limit: usize) -> Self {
        let blank = |text: &String| text.chars().all(verbatim_text::is_python_space);
        let Some(text) = text.filter(|text| !blank(text)) else {
            return Self::Blank;
        };
        match text.chars().count() {
            short if short < limit => Self::Whole(text),
            long => Self::Long(long),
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

/// Declares each kind of work once, as local or held: its type, with what it is asked
/// with; what it answers; and the [`Act`](verbatim_model::act::Act) it makes on Windows
/// outside the batch, a row of the real-API matrix, `None` for a read.
macro_rules! works {
    (
        local {$(
            $(#[$doc:meta])*
            $work:ident $(($input:ty))? => $done:ty, act $act:expr;
        )+}
        held {$(
            $(#[$held_doc:meta])*
            $held:ident $(($held_input:ty))? => $held_done:ty, act $held_act:expr;
        )+}
    ) => {
        $(
            $(#[$doc])*
            #[derive(Debug)]
            pub struct $work $((pub $input))?;

            impl Blocking for $work {
                type Done = $done;

                fn asked(self, number: RequestNumber, trace: TraceId) -> Effect {
                    let asks = |answer| Asked::$work(self, answer);
                    Effect::Work(Work::new((number, trace), asks))
                }

                fn done(done: WorkDone) -> Option<$done> {
                    match done {
                        WorkDone::$work(done) => Some(done),
                        _ => None,
                    }
                }
            }

            impl LocalWork for $work {
                fn answer(done: $done) -> WorkDone {
                    WorkDone::$work(done)
                }
            }
        )+

        $(
            $(#[$held_doc])*
            #[derive(Debug, Serialize)]
            pub struct $held $((pub $held_input))?;

            impl $held {
                /// The work was done, giving `done`.
                #[must_use]
                pub fn done(self, done: $held_done) -> HeldDone {
                    HeldDone::$held(done)
                }
            }

            impl Blocking for $held {
                type Done = $held_done;

                fn asked(self, request: RequestNumber, trace: TraceId) -> Effect {
                    let work = Held::$held(self);
                    Effect::Act(ShellAct::Work(HeldWork { request, trace, work }))
                }

                fn done(done: WorkDone) -> Option<$held_done> {
                    match done {
                        WorkDone::Held(HeldDone::$held(done)) => Some(done),
                        _ => None,
                    }
                }
            }
        )+

        /// A local work as the shell does it, with the one answer its kind takes.
        pub enum Asked {
            $(
                $(#[$doc])*
                $work($work, WorkAnswer<$work>),
            )+
        }

        impl fmt::Debug for Asked {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                match self {
                    $(Self::$work(work, _) => work.fmt(f),)+
                }
            }
        }

        #[cfg(test)]
        impl Asked {
            /// The act it makes, as its row says.
            pub(crate) const fn act(&self) -> Option<verbatim_model::act::Act> {
                match self {
                    $(Self::$work(..) => $act,)+
                }
            }
        }

        /// A held work as the shell does it, each answered by its own `done`.
        #[derive(Debug, Serialize)]
        pub enum Held {
            $(
                $(#[$held_doc])*
                $held($held),
            )+
        }

        #[cfg(test)]
        impl Held {
            /// The act it makes, as its row says.
            const fn act(&self) -> Option<verbatim_model::act::Act> {
                match self {
                    $(Self::$held(..) => $held_act,)+
                }
            }
        }

        /// What a held work gave, whose line holds all of it.
        #[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
        pub enum HeldDone {
            $(
                #[doc = concat!("What [`", stringify!($held), "`] gave.")]
                $held($held_done),
            )+
        }

        /// What the shell answers: of local work, made only through a [`WorkAnswer`].
        #[derive(Clone, Debug)]
        pub enum WorkDone {
            $(
                #[doc = concat!("What [`", stringify!($work), "`] gave.")]
                $work($done),
            )+
            /// What a held work gave.
            Held(HeldDone),
        }
    };
}

works! {
    local {
        /// Finds the foreground window.
        ForegroundWindow => Option<WindowHandle>, act None;
        /// Reads the acceptance facts of these windows, each found or gone, in the
        /// order asked.
        Acceptance(Vec<WindowHandle>) => Vec<(WindowHandle, WindowRead)>, act None;
        /// Finds the window NVDA's `objectWithFocus` or `objectInForeground`
        /// starts from.
        FocusWindow(StartWindow) => FocusWindowRead, act None;
        /// Finds the foreground thread's focus window, if it is a child of this one at any
        /// depth, as `isDescendantWindow` finds it for `SDMChild`
        /// (`NVDAObjects/IAccessible/msOffice.py` 67 to 75), and this one's program answers for it.
        FocusInside(WindowHandle) => Option<Box<WindowFacts>>, act None;
    }
    held {
        /// Reads the clipboard's text, given whole where it is shorter than this many
        /// characters. The program that copied it may be asked for it only now.
        ReadClipboard(usize) => ClipboardText, act None;
    }
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU64;

    use verbatim_protocol::peer::{RequestNumber, fixtures};

    use super::{Asked, Blocking as _, ClipboardText, ForegroundWindow};
    use crate::{Effect, WorkFailed};

    /// A work that failed is answered so, under its number.
    #[test]
    fn a_work_fails() {
        let number = RequestNumber(NonZeroU64::MIN.saturating_add(6));
        let Effect::Work(work) = ForegroundWindow.asked(number, fixtures::TRACE) else {
            panic!("it is local");
        };
        let Asked::ForegroundWindow(_, answer) = work.ask() else {
            panic!("asked as the foreground window's work");
        };
        let (answered, done) = answer.failed().into_parts();
        let why = done.expect_err("nothing done");
        assert_eq!((answered, why), (number, WorkFailed::Failed));
    }

    /// Whether the clipboard's text is blank is judged as Python's `isspace` does, on
    /// the whole of it, and it is counted by code points, as Python counts it.
    #[test]
    fn the_clipboards_text_is_judged_whole_and_counted_as_python_counts_it() {
        let of = |text: &str| ClipboardText::of(Some(text.to_owned()), 4);
        let whole = |text: &str| ClipboardText::Whole(text.to_owned());
        assert_eq!(ClipboardText::of(None, 4), ClipboardText::Blank);
        assert_eq!(of(""), ClipboardText::Blank);
        assert_eq!(of(" \r\n\t\u{a0}\u{1f}     "), ClipboardText::Blank);
        assert_eq!(of("     a"), ClipboardText::Long(6));
        assert_eq!(of("abc"), whole("abc"));
        assert_eq!(of("abcd"), ClipboardText::Long(4));
        // Each is two of Windows' units and one of Python's characters.
        assert_eq!(
            of("\u{1f600}\u{1f600}\u{1f600}"),
            whole("\u{1f600}\u{1f600}\u{1f600}")
        );
    }
}
