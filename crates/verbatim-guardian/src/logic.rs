//! The guardian's pure rules (ADR 0010, "The guardian"): what a Core's
//! exit means, the restart breaker, the busy stamp's reads, what a launch's
//! request is answered, what a generation's end leads to, and the wait for
//! a dead Core's generation. Nothing here calls Windows; the generation's
//! job is reached through [`Generation`], so that a test's own job
//! drives every rule.

use std::collections::BTreeSet;
use std::io;
use std::num::{NonZeroU32, NonZeroU64};
use std::time::Duration;

use serde::Serialize;
use verbatim_model::{CORE_ACTIVITY_LIMIT, CoreThread};
pub use verbatim_protocol::peer::end::CRASH_EXIT_BOUND;
use verbatim_protocol::peer::end::{CoreEnd, CoreExit, TERMINATED_BOUND};

/// How long the breaker remembers an abnormal exit: NVDA's window.
pub const BREAKER_WINDOW: Duration = Duration::from_secs(120);

/// Core not `started` within this of when it exists ([`start_within`]) is a
/// hung start, until the longest start is measured. No synthesizer's start is part of it: Core
/// waits for none.
pub const STARTUP_LIMIT: Duration = Duration::from_secs(14);

/// Core not exited within this of `exiting`, or of a stop the guardian
/// set, is hung.
pub const EXITING_LIMIT: Duration = Duration::from_secs(15);

/// A launch's request: from its connection to its close.
pub const CONNECTION_DEADLINE: Duration = Duration::from_secs(1);

/// The most processes of a dead generation in the guardian's wait at once,
/// leaving the rest of its 63 handles for its own.
pub const MOST_WATCHED: usize = 56;

/// Starts a process with `start`, and gives with it when it is due to be up:
/// `limit` after `start` returned, by `clock`. Windows can hold a process's
/// creation for longer than the limit, as for the scan of a new program file,
/// and none of that is the process's own time. One that exists and that nothing could
/// name or judge is ended by `end`, so that its end has its line.
///
/// # Errors
///
/// Those of `start` and of `clock`, or an id of 0, and with them why `end` could not
/// end it.
pub fn start_within<P>(
    limit: Duration,
    start: impl FnOnce() -> io::Result<(P, u32)>,
    clock: impl FnOnce() -> io::Result<Duration>,
    end: impl FnOnce(&P) -> io::Result<()>,
) -> io::Result<(P, NonZeroU32, Duration)> {
    let (process, pid) = start()?;
    let judged = NonZeroU32::new(pid)
        .ok_or_else(|| io::Error::other("its process id reads as 0"))
        .and_then(|pid| Ok((pid, clock()?.saturating_add(limit))));
    match judged {
        Ok((pid, due)) => Ok((process, pid, due)),
        Err(why) => match end(&process) {
            Ok(()) => Err(why),
            Err(error) => Err(io::Error::other(format!(
                "{why}; and it could not be ended: {error}"
            ))),
        },
    }
}

/// What the guardian does at a generation's end if no launch is taking
/// over.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Then {
    /// Start a new Core.
    Restart,
    /// Exit.
    Exit,
}

/// The session mark: whether the session may be ending.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Session {
    /// It is not ending.
    Going,
    /// `WM_QUERYENDSESSION` came, and no `WM_ENDSESSION` yet.
    MayEnd,
}

/// Whether the next Core starts with its extensions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Extensions {
    /// As usual.
    On,
    /// The breaker's last restart: `--extensions-off`.
    Off,
}

/// The restart breaker: the times of Core's abnormal exits within its
/// window, on the guardian's unbiased clock.
#[derive(Debug, Default)]
pub struct Breaker {
    exits: Vec<Duration>,
}

impl Breaker {
    /// Counts an abnormal exit at `now`: the first and second restart, the
    /// third within the window exits.
    pub fn count(&mut self, now: Duration) -> Then {
        self.forget(now);
        self.exits.push(now);
        if self.exits.len() >= 3 {
            Then::Exit
        } else {
            Then::Restart
        }
    }

    /// Whether a Core started at `now` has its extensions: off after the
    /// second abnormal exit within the window.
    #[must_use]
    pub fn extensions(&self, now: Duration) -> Extensions {
        let recent = self
            .exits
            .iter()
            .filter(|at| now.saturating_sub(**at) < BREAKER_WINDOW)
            .count();
        if recent >= 2 {
            Extensions::Off
        } else {
            Extensions::On
        }
    }

    /// The exits it holds, for the log at its third.
    #[must_use]
    pub fn history(&self) -> &[Duration] {
        &self.exits
    }

    fn forget(&mut self, now: Duration) {
        self.exits
            .retain(|at| now.saturating_sub(*at) < BREAKER_WINDOW);
    }
}

/// Which confirming read the watch is at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Confirm {
    /// The second read of the value, past the Core activity limit.
    First,
    /// The third.
    Second,
}

/// The watch of `reducer_busy`, moved by one periodic read a Core activity
/// limit apart.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StampWatch {
    /// Core's thread was waiting at the last read.
    Idle,
    /// The last read saw this turn for the first time.
    Busy {
        /// The turn's stamp.
        value: NonZeroU64,
    },
    /// Later reads saw the same turn.
    Confirming {
        /// The turn's stamp.
        value: NonZeroU64,
        /// The read reached.
        read: Confirm,
    },
}

/// What a read of the stamp judged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// Nothing to act on.
    Fine,
    /// The read saw the turn the last one did, and is not the fourth to.
    Again {
        /// The turn's stamp.
        value: NonZeroU64,
        /// The read it was.
        read: Confirm,
    },
    /// Four reads saw one turn: Core's thread is stuck.
    Stuck {
        /// The turn's stamp.
        value: NonZeroU64,
    },
}

impl Verdict {
    /// The stamp of a turn seen again, and how many reads have now seen it:
    /// 2, 3 or 4.
    #[must_use]
    pub const fn seen_again(self) -> Option<(NonZeroU64, u8)> {
        match self {
            Self::Fine => None,
            Self::Again {
                value,
                read: Confirm::First,
            } => Some((value, 2)),
            Self::Again {
                value,
                read: Confirm::Second,
            } => Some((value, 3)),
            Self::Stuck { value } => Some((value, 4)),
        }
    }
}

impl StampWatch {
    /// Moves the watch by a read of Core's thread, `thread`.
    #[must_use]
    pub fn read(self, thread: CoreThread) -> (Self, Verdict) {
        let value = match thread {
            CoreThread::Waiting => return (Self::Idle, Verdict::Fine),
            CoreThread::Busy { since } => since,
        };
        let read = match self {
            Self::Busy { value: seen } if seen == value => Confirm::First,
            Self::Confirming {
                value: seen,
                read: Confirm::First,
            } if seen == value => Confirm::Second,
            Self::Confirming {
                value: seen,
                read: Confirm::Second,
            } if seen == value => return (Self::Idle, Verdict::Stuck { value }),
            Self::Idle | Self::Busy { .. } | Self::Confirming { .. } => {
                return (Self::Busy { value }, Verdict::Fine);
            }
        };
        (
            Self::Confirming { value, read },
            Verdict::Again { value, read },
        )
    }
}

/// Whether the guardian judges this Core's turns by the Core activity
/// limit: from Core's `started`, in normal use (2026-12-20).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Judging {
    /// Off, before Core has started: no reads and no reading timer.
    Off,
    /// On, with its watch and the time of its next read.
    On {
        /// The watch.
        watch: StampWatch,
        /// When the next read is due.
        next: Duration,
    },
}

impl Judging {
    /// The judgement for a Core started at `now`.
    #[must_use]
    pub const fn starting(now: Duration) -> Self {
        Self::On {
            watch: StampWatch::Idle,
            next: now.saturating_add(CORE_ACTIVITY_LIMIT),
        }
    }

    /// When the guardian must wake to read, if it reads at all.
    #[must_use]
    pub const fn due(&self) -> Option<Duration> {
        match self {
            Self::Off => None,
            Self::On { next, .. } => Some(*next),
        }
    }

    /// Reads the stamp through `read` if a read is due at `now`.
    pub fn read_if_due(&mut self, now: Duration, read: impl FnOnce() -> CoreThread) -> Verdict {
        match self {
            Self::Off => Verdict::Fine,
            Self::On { next, .. } if now < *next => Verdict::Fine,
            Self::On { watch, next } => {
                let (moved, verdict) = watch.read(read());
                *watch = moved;
                *next = now.saturating_add(CORE_ACTIVITY_LIMIT);
                verdict
            }
        }
    }

    /// Discards the reads under way, at a resume from sleep.
    pub fn resume(&mut self) {
        if let Self::On { watch, .. } = self {
            *watch = StampWatch::Idle;
        }
    }
}

/// Whether Core was asked to stop when it exited.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Asked {
    /// No: it exited of itself, or was ended for a hang.
    Unasked,
    /// The guardian set a stop event, with what to do after; or Core began
    /// a quit of its own ([`Self::or_quitting`]).
    Stop(Then),
}

impl Asked {
    /// Whether a Core's end was asked for, however it ended: by the guardian's
    /// stop, if it set one, or else by Core's own word that it is `quitting`,
    /// after which it is never restarted.
    #[must_use]
    pub const fn or_quitting(self, quitting: bool) -> Self {
        match (self, quitting) {
            (Self::Unasked, true) => Self::Stop(Then::Exit),
            (asked, _) => asked,
        }
    }
}

/// What Core's end leads to, and what the breaker held as it was judged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Judgement {
    /// What the guardian does once the generation is gone.
    pub then: Then,
    /// How many abnormal ends the breaker holds, this one among them; none
    /// where the breaker was not asked.
    pub counted: Option<usize>,
}

/// What Core's exit leads to: a stop's `then` whatever the
/// code; a quit or a failed start exits; any other exit is counted in the
/// breaker while the session is going, and restarts uncounted while it may
/// be ending.
pub fn judge_exit(
    asked: Asked,
    exit: CoreExit,
    session: Session,
    breaker: &mut Breaker,
    now: Duration,
) -> Judgement {
    let uncounted = |then| Judgement {
        then,
        counted: None,
    };
    match (asked, exit) {
        (Asked::Stop(then), _) => uncounted(then),
        (Asked::Unasked, CoreExit::Ended(CoreEnd::Stopped | CoreEnd::StartFailed)) => {
            uncounted(Then::Exit)
        }
        (Asked::Unasked, _) => match session {
            Session::MayEnd => uncounted(Then::Restart),
            Session::Going => Judgement {
                then: breaker.count(now),
                counted: Some(breaker.history().len()),
            },
        },
    }
}

/// What the guardian does at a generation's end.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum After {
    /// It exits.
    Exit,
    /// It starts a new Core.
    Start,
    /// It holds the restart until the session's end is decided.
    AwaitSession,
}

/// The one rule at a generation's end: a launch taking over
/// makes the guardian exit; else `then` decides, a restart held while the
/// session may be ending.
#[must_use]
pub const fn after_generation(handing_over: bool, then: Then, session: Session) -> After {
    match (handing_over, then, session) {
        (true, _, _) | (false, Then::Exit, _) => After::Exit,
        (false, Then::Restart, Session::Going) => After::Start,
        (false, Then::Restart, Session::MayEnd) => After::AwaitSession,
    }
}

/// A process of a dead generation, as the guardian opens it.
#[derive(Debug)]
pub enum Opened<P> {
    /// Opened, and confirmed in the job.
    Process(P),
    /// Not waited on: its open failed, or it is not in the job; logged by
    /// the opener.
    Passed,
}

/// The generation's job, as the generation wait reaches it.
pub trait Generation {
    /// A process handle the guardian waits on.
    type Process;

    /// The job's process ids, or `None` when they cannot be read, logged
    /// by the reader.
    fn list(&self) -> Option<Vec<u32>>;
    /// Opens `pid` and confirms it is in the job.
    fn open(&self, pid: u32) -> Opened<Self::Process>;
    /// Ends every process of the job; a failure is logged by the caller
    /// and the bound still applies.
    fn terminate(&self);
    /// Logs a process's exit, with its code.
    fn exited(&self, pid: u32, process: &Self::Process);
    /// Logs a process still there at the bound, as a defect.
    fn left(&self, pid: u32, process: &Self::Process);
}

/// The processes of a dead generation in the wait: at most
/// [`MOST_WATCHED`], refilled as each exits from the ids still to open, the
/// list read again when they run out.
#[derive(Debug)]
pub struct Watched<P> {
    processes: Vec<(u32, P)>,
    to_open: Vec<u32>,
    /// Every id this wait has taken from a list, so none is waited on
    /// twice.
    taken: BTreeSet<u32>,
}

/// Whether the job's list could be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Listed {
    Read,
    Unread,
}

impl<P> Watched<P> {
    fn new() -> Self {
        Self {
            processes: Vec::new(),
            to_open: Vec::new(),
            taken: BTreeSet::new(),
        }
    }

    /// Fills the free places, reading the list again when no id is left
    /// to open.
    fn refill(&mut self, generation: &impl Generation<Process = P>) -> Listed {
        loop {
            while self.processes.len() < MOST_WATCHED
                && let Some(pid) = self.to_open.pop()
            {
                if let Opened::Process(process) = generation.open(pid) {
                    self.processes.push((pid, process));
                }
            }
            if self.processes.len() >= MOST_WATCHED || !self.to_open.is_empty() {
                return Listed::Read;
            }
            let Some(listed) = generation.list() else {
                return Listed::Unread;
            };
            let fresh: Vec<u32> = listed
                .into_iter()
                .filter(|pid| self.taken.insert(*pid))
                .collect();
            if fresh.is_empty() {
                return Listed::Read;
            }
            self.to_open = fresh;
        }
    }

    fn is_empty(&self) -> bool {
        self.processes.is_empty() && self.to_open.is_empty()
    }

    fn exited(&mut self, index: usize, generation: &impl Generation<Process = P>) {
        if index < self.processes.len() {
            let (pid, process) = self.processes.swap_remove(index);
            generation.exited(pid, &process);
        }
    }

    /// The processes waited on, in the order a wake's index names them.
    pub fn waited(&self) -> impl Iterator<Item = &P> {
        self.processes.iter().map(|(_, process)| process)
    }
}

/// The token that the old generation is gone, which starting a Core and
/// the guardian's exit each take; only [`GenerationWait`]'s end makes one.
#[derive(Debug)]
pub struct GenerationGone {
    _private: (),
}

impl GenerationGone {
    /// The token at the guardian's start, when no generation has run: its
    /// one other maker, which only the guardian's start calls.
    #[must_use]
    pub(crate) const fn at_start() -> Self {
        Self { _private: () }
    }
}

/// What the generation wait holds after the job was ended.
#[derive(Debug)]
pub enum Remaining<P> {
    /// Its processes, waited on.
    Watched(Watched<P>),
    /// Its list could not be read: the bound is waited with no handles.
    Unlisted,
}

/// The wait for a dead Core's generation, moving only forward.
#[derive(Debug)]
pub enum GenerationWait<P> {
    /// The guardian ended Core at a hang, and waits for its exit.
    CoreExiting {
        /// Core's process.
        core: P,
        /// Its id.
        pid: u32,
        /// When the job is ended with it still there.
        bound: Duration,
    },
    /// Core's children shut down cleanly.
    Clean {
        /// When the job is ended.
        deadline: Duration,
        /// The processes waited on.
        watched: Watched<P>,
    },
    /// The job was ended; its processes exit.
    Terminated {
        /// When the wait gives up on what is left.
        bound: Duration,
        /// What is left.
        remaining: Remaining<P>,
    },
}

/// Where the generation wait is after a step.
#[derive(Debug)]
pub enum Progress<P> {
    /// Still waiting.
    Waiting(GenerationWait<P>),
    /// The generation is gone.
    Gone(GenerationGone),
}

/// What moves the generation wait.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GenerationEvent {
    /// The waited process at this index exited.
    Exited(usize),
    /// Time passed: a deadline or bound may have come.
    Time,
}

impl<P> GenerationWait<P> {
    /// The wait after Core exited of itself, at `now`.
    pub fn after_exit(
        generation: &impl Generation<Process = P>,
        now: Duration,
        limit: Duration,
    ) -> Progress<P> {
        Self::clean(generation, now, limit)
    }

    /// The wait after the guardian ended Core, at `now`.
    pub const fn after_ending(core: P, pid: u32, now: Duration) -> Self {
        Self::CoreExiting {
            core,
            pid,
            bound: now.saturating_add(TERMINATED_BOUND),
        }
    }

    fn clean(
        generation: &impl Generation<Process = P>,
        now: Duration,
        limit: Duration,
    ) -> Progress<P> {
        let mut watched = Watched::new();
        match watched.refill(generation) {
            Listed::Unread => Self::terminate(generation, now, Remaining::Unlisted),
            Listed::Read if watched.is_empty() => Progress::Gone(GenerationGone { _private: () }),
            Listed::Read => Progress::Waiting(Self::Clean {
                deadline: now.saturating_add(limit),
                watched,
            }),
        }
    }

    fn terminate(
        generation: &impl Generation<Process = P>,
        now: Duration,
        remaining: Remaining<P>,
    ) -> Progress<P> {
        generation.terminate();
        let remaining = match remaining {
            Remaining::Watched(mut watched) => match watched.refill(generation) {
                Listed::Read if watched.is_empty() => {
                    return Progress::Gone(GenerationGone { _private: () });
                }
                Listed::Read | Listed::Unread => Remaining::Watched(watched),
            },
            Remaining::Unlisted => Remaining::Unlisted,
        };
        Progress::Waiting(Self::Terminated {
            bound: now.saturating_add(TERMINATED_BOUND),
            remaining,
        })
    }

    /// Moves the wait by `event` at `now`; `limit` is the readers' clean
    /// shutdown limit.
    pub fn step(
        self,
        generation: &impl Generation<Process = P>,
        event: GenerationEvent,
        now: Duration,
        limit: Duration,
    ) -> Progress<P> {
        match (self, event) {
            (Self::CoreExiting { core, pid, .. }, GenerationEvent::Exited(0)) => {
                generation.exited(pid, &core);
                Self::clean(generation, now, limit)
            }
            // Its readers' clean end is not waited for: what holds it, such
            // as a disk that stands still, may hold it for long, and speech
            // waits for the next Core.
            (Self::CoreExiting { bound, .. }, _) if now >= bound => {
                Self::terminate(generation, now, Remaining::Watched(Watched::new()))
            }
            (
                Self::Clean {
                    deadline,
                    mut watched,
                },
                event,
            ) => {
                if let GenerationEvent::Exited(index) = event {
                    watched.exited(index, generation);
                    if watched.refill(generation) == Listed::Unread {
                        return Self::terminate(generation, now, Remaining::Unlisted);
                    }
                    if watched.is_empty() {
                        return Progress::Gone(GenerationGone { _private: () });
                    }
                }
                if now >= deadline {
                    Self::terminate(generation, now, Remaining::Watched(watched))
                } else {
                    Progress::Waiting(Self::Clean { deadline, watched })
                }
            }
            (Self::Terminated { bound, remaining }, event) => {
                let remaining = match (remaining, event) {
                    (Remaining::Watched(mut watched), GenerationEvent::Exited(index)) => {
                        watched.exited(index, generation);
                        // An unread list leaves the bound to decide.
                        match watched.refill(generation) {
                            Listed::Read if watched.is_empty() => {
                                return Progress::Gone(GenerationGone { _private: () });
                            }
                            Listed::Read | Listed::Unread => Remaining::Watched(watched),
                        }
                    }
                    (remaining, _) => remaining,
                };
                if now >= bound {
                    if let Remaining::Watched(watched) = &remaining {
                        for (pid, process) in &watched.processes {
                            generation.left(*pid, process);
                        }
                    }
                    Progress::Gone(GenerationGone { _private: () })
                } else {
                    Progress::Waiting(Self::Terminated { bound, remaining })
                }
            }
            (wait @ Self::CoreExiting { .. }, _) => Progress::Waiting(wait),
        }
    }

    /// The processes the wait waits on, in the order a wake's index names
    /// them.
    pub fn waited(&self) -> Vec<&P> {
        match self {
            Self::CoreExiting { core, .. } => vec![core],
            Self::Clean { watched, .. }
            | Self::Terminated {
                remaining: Remaining::Watched(watched),
                ..
            } => watched.waited().collect(),
            Self::Terminated {
                remaining: Remaining::Unlisted,
                ..
            } => Vec::new(),
        }
    }

    /// When the wait must wake.
    #[must_use]
    pub const fn due(&self) -> Duration {
        match self {
            Self::CoreExiting { bound, .. } | Self::Terminated { bound, .. } => *bound,
            Self::Clean { deadline, .. } => *deadline,
        }
    }
}

#[cfg(test)]
#[path = "logic_tests.rs"]
mod tests;
