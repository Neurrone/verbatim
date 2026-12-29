//! The blocking work a job may wait for on Core's own side, a closed list
//! (ADR 0007, "The rewrite", "How a feature's control flow is written"), whose
//! `works!` declares each kind once. Core's shell does it.

use std::fmt;
use std::marker::PhantomData;

use verbatim_model::{TraceId, WindowHandle};
use verbatim_protocol::peer::window::WindowFacts;
use verbatim_protocol::peer::{Program, ProgramOf, RequestNumber, Time};

use super::failure::WorkFailed;

/// Work a job waits for with [`Cx::blocking`](crate::Cx::blocking).
pub trait Blocking: Sized + Send + 'static {
    /// What it answers.
    type Done: Send + 'static;

    /// The work as the shell does it, to be answered by `answer`.
    fn asked(self, answer: WorkAnswer<Self>) -> Asked;

    /// Its answer; `None` when `done` is another work's.
    fn done(done: WorkDone) -> Option<Self::Done>;

    /// Its answer as the shell gives it.
    fn answer(done: Self::Done) -> WorkDone;
}

/// Blocking work Core asks of its shell: its number, the work, and the time
/// after which it is not to start.
#[derive(Debug)]
pub struct Work {
    number: RequestNumber,
    asked: Asked,
    not_after: Time,
    trace: TraceId,
}

impl Work {
    /// The work `work` of number `number`, which the job of trace `trace`
    /// waits for.
    pub(crate) fn new(
        (number, trace): (RequestNumber, TraceId),
        work: impl Blocking,
        not_after: Time,
    ) -> Self {
        let answer = WorkAnswer {
            number,
            kind: PhantomData,
        };
        Self {
            number,
            asked: work.asked(answer),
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
    pub const fn asked(&self) -> &Asked {
        &self.asked
    }

    /// The time after which it is not to start.
    #[must_use]
    pub const fn not_after(&self) -> Time {
        self.not_after
    }

    /// The work with the one answer its kind takes, so that no work is
    /// answered with another's.
    #[must_use]
    pub fn ask(self) -> Asked {
        self.asked
    }
}

/// The one answer of a work of kind `W`: only Core makes it, from the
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

impl<W: Blocking> WorkAnswer<W> {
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

    /// The work had not started in time.
    #[must_use]
    pub fn not_started(self) -> WorkAnswered {
        WorkAnswered::new(self.number, Err(WorkFailed::NotStarted))
    }
}

/// A work's answer, as [`WorkAnswer`] made it: its number, and what it gave
/// or why it gave nothing.
#[derive(Clone, Debug)]
pub struct WorkAnswered {
    number: RequestNumber,
    done: Result<WorkDone, WorkFailed>,
}

impl WorkAnswered {
    /// The answer as it was made: by [`WorkAnswer`], or in a test by hand.
    pub(crate) const fn new(number: RequestNumber, done: Result<WorkDone, WorkFailed>) -> Self {
        Self { number, done }
    }

    /// Its work's number, and what the work gave or why it gave nothing.
    pub(crate) fn into_parts(self) -> (RequestNumber, Result<WorkDone, WorkFailed>) {
        (self.number, self.done)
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

/// Declares each kind of work once: its type, with what it is asked with; what
/// it answers; and the [`Act`](verbatim_model::act::Act) it makes on Windows
/// outside the batch, a row of the real-API matrix, `None` for a read.
macro_rules! works {
    ($(
        $(#[$doc:meta])*
        $work:ident $(($input:ty))? => $done:ty, act $act:expr;
    )+) => {
        $(
            $(#[$doc])*
            #[derive(Debug)]
            pub struct $work $((pub $input))?;

            impl Blocking for $work {
                type Done = $done;

                fn asked(self, answer: WorkAnswer<Self>) -> Asked {
                    Asked::$work(self, answer)
                }

                fn done(done: WorkDone) -> Option<$done> {
                    match done {
                        WorkDone::$work(done) => Some(done),
                        _ => None,
                    }
                }

                fn answer(done: $done) -> WorkDone {
                    WorkDone::$work(done)
                }
            }
        )+

        /// A work as the shell does it, with the one answer its kind takes.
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

        /// What the shell answers, made only through a [`WorkAnswer`].
        #[derive(Clone, Debug)]
        pub enum WorkDone {
            $(
                #[doc = concat!("What [`", stringify!($work), "`] gave.")]
                $work($done),
            )+
        }
    };
}

works! {
    /// Finds the foreground window.
    ForegroundWindow => Option<WindowHandle>, act None;
    /// Reads the acceptance facts of these windows, each found or gone, in the
    /// order asked.
    Acceptance(Vec<WindowHandle>) => Vec<(WindowHandle, WindowRead)>, act None;
    /// Finds the window NVDA's `objectWithFocus` or `objectInForeground`
    /// starts from.
    FocusWindow(StartWindow) => FocusWindowRead, act None;
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU64;

    use verbatim_protocol::peer::{RequestNumber, Time, fixtures};

    use super::{Asked, ForegroundWindow, Work, WorkAnswer, WorkAnswered};
    use crate::WorkFailed;

    /// A work that failed or had not started in time is answered so, under
    /// its number.
    #[test]
    fn a_work_fails_or_did_not_start() {
        let number = RequestNumber(NonZeroU64::MIN.saturating_add(6));
        let failed = |end: fn(WorkAnswer<ForegroundWindow>) -> WorkAnswered| {
            let work = Work::new((number, fixtures::TRACE), ForegroundWindow, Time(90));
            let Asked::ForegroundWindow(_, answer) = work.ask() else {
                panic!("asked as the foreground window's work");
            };
            let (number, done) = end(answer).into_parts();
            (number, done.expect_err("nothing done"))
        };
        assert_eq!(
            [failed(WorkAnswer::failed), failed(WorkAnswer::not_started)],
            [
                (number, WorkFailed::Failed),
                (number, WorkFailed::NotStarted)
            ]
        );
    }
}
