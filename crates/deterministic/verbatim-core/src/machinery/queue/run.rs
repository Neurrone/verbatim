//! An entry of the queue and its run: how it was placed, its task, and what its
//! pause waits for.

use std::panic::Location;
use std::pin::Pin;
use std::sync::mpsc::Sender;
use std::task::{Context, Poll};

use verbatim_model::KeySeq;
use verbatim_protocol::cause::Cause;
use verbatim_protocol::peer::{RequestNumber, Time};

use super::Resume;
use crate::features::Job;
use crate::machinery::cx::{Cx, Worked};
use crate::machinery::failure::GaveUp;
use crate::machinery::keys::HeldKey;
use crate::machinery::kinds::Kind;
use crate::machinery::started::About;
use crate::machinery::tickets::{Awaited, Due, TimerNumber};

/// Where a job waits: its name, and the line of code.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct WaitPoint {
    pub(super) job: &'static str,
    pub(super) at: &'static Location<'static>,
}

impl WaitPoint {
    /// The job's name.
    #[must_use]
    pub const fn job(&self) -> &'static str {
        self.job
    }

    /// The line of code.
    #[must_use]
    pub const fn at(&self) -> &'static Location<'static> {
        self.at
    }
}

impl std::fmt::Debug for WaitPoint {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(formatter, "{} at {}", self.job, self.at)
    }
}

/// An entry's number, counted up as entries arrive.
#[derive(
    Clone,
    Copy,
    Debug,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Default,
    serde::Serialize,
    serde::Deserialize,
)]
pub(crate) struct EntryId(pub(super) u64);

impl EntryId {
    /// Before the first entry's.
    pub(in crate::machinery) const NONE_YET: Self = Self(0);
}

/// A job's future. One that gives up says nothing, and its key goes.
pub type Running = Pin<Box<dyn Future<Output = Result<(), GaveUp>>>>;

/// A started entry's job, which its entry holds at the front, as it is
/// polled or paused, so that no entry is there without its job. The reducer
/// polls it with its entry taken out of the queue, outside Core's records,
/// since the job uses them as it runs.
pub(crate) struct Task(Running);

impl Task {
    /// The task of `job`'s future.
    pub(in crate::machinery) fn new(running: Running) -> Self {
        Self(running)
    }

    /// Runs its job to its next wait or its end.
    pub(in crate::machinery) fn poll(
        &mut self,
        context: &mut Context<'_>,
    ) -> Poll<Result<(), GaveUp>> {
        self.0.as_mut().poll(context)
    }
}

impl std::fmt::Debug for Task {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("Task")
    }
}

/// An entry: its name and its job.
pub trait Entry: Sized {
    /// Its name in logs and dumps.
    fn name(&self) -> &'static str;

    /// What it is about, from what it holds: no call is made for it. Each job
    /// says it, one about nothing with [`About::NOTHING`], so that one that
    /// has a window cannot leave it out unseen.
    fn about(&self) -> About;

    /// Its job.
    fn run(self, cx: Cx) -> Running;
}

// So a waiting job holds no `Cx`.
const _: () = {
    const fn sent<T: Send>() {}
    sent::<Job>();
};

/// A job as it arrives, to be queued.
#[derive(Debug)]
pub(crate) struct Arrival {
    pub(in crate::machinery) kind: Kind,
    pub(in crate::machinery) job: Job,
    pub(in crate::machinery) awaits: Awaiting,
    /// What began its trace.
    pub(in crate::machinery) cause: Cause,
}

/// What waits for an arrival's job. A press's job is no result, so a key and
/// a ticket never wait for the same one.
#[derive(Debug)]
pub(crate) enum Awaiting {
    Nothing,
    /// The key of its press, which the hook held, and which goes to the
    /// program once the job ends, if it has not gone or been dropped before.
    Key(HeldKey),
    /// What it is a result of, whose ticket can take it out of the queue
    /// while it waits.
    Result(Awaited),
}

impl Awaiting {
    /// Whether the job is a result of `of`.
    pub(super) fn is_result_of(&self, of: Awaited) -> bool {
        match self {
            Self::Result(result) => *result == of,
            Self::Nothing | Self::Key(_) => false,
        }
    }
}

/// An entry waiting in the queue.
#[derive(Debug)]
pub(crate) struct Waiting {
    pub(in crate::machinery) id: EntryId,
    pub(in crate::machinery) latest_key: KeySeq,
    pub(in crate::machinery) arrival: Arrival,
    /// The step that queued it.
    pub(in crate::machinery) joined: Time,
    /// Where it joined.
    pub(in crate::machinery) placed: Placed,
}

/// Where an entry joined: behind every entry, or, a desktop switch, ahead
/// of them, where NVDA handles it inside its drain.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Placed {
    Back,
    Front,
}

/// The round: the entries one pump runs, none of which is replaced.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(super) enum Round {
    /// The round that runs, to its last entry: none past it runs before a
    /// pump.
    Open { last: EntryId },
    /// Entries joined while nothing ran, claimed for the coming round,
    /// which begins at the pump: none of them is replaced meanwhile.
    Claimed { last: EntryId },
    /// The pump job is the front: the round closes at its end, holding
    /// what it queued and what joined while it ran.
    Pumping,
}

impl Default for Round {
    fn default() -> Self {
        Self::Open {
            last: EntryId::default(),
        }
    }
}

impl Round {
    /// Its last entry that runs, `None` while none of it may run yet.
    pub(super) const fn runs_to(self) -> Option<EntryId> {
        match self {
            Self::Open { last } => Some(last),
            Self::Claimed { .. } | Self::Pumping => None,
        }
    }

    /// Whether a newer entry may replace `entry`: only one past it.
    pub(super) fn past(self, entry: &Waiting) -> bool {
        match self {
            Self::Open { last } | Self::Claimed { last } => entry.id > last,
            Self::Pumping => false,
        }
    }
}

/// The running job.
pub(crate) struct Run {
    pub(in crate::machinery) waits: Waits,
    #[cfg(feature = "sim")]
    pub(in crate::machinery) reads: crate::machinery::reads::Reads,
}

/// What a job reads for, which says what ends its waits at a check.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(in crate::machinery) enum Reads {
    /// A focus, foreground or menu start that an event told, not committed yet:
    /// it gives way to a newer one too ([`Jobs::newer_focus_waits`]).
    ///
    /// [`Jobs::newer_focus_waits`]: super::Jobs::newer_focus_waits
    ToldFocus,
    /// Anything else, such as a change, what a committed focus says, or the
    /// focus as Core reads it of its own accord.
    #[default]
    Else,
}

/// What the running job awaits. Each wait holds when its chain of requests,
/// or its blocking work, began, from which the chain's one due time is
/// counted (ADR 0003); another kind of wait ends the chain (Claude,
/// 2026-12-04).
pub(in crate::machinery) enum Waits {
    /// Nothing: it can be polled. `chain` is when its chain of requests
    /// began, if it has one, which its next request keeps.
    Nothing { chain: Option<Time> },
    /// The answer of this request, which reads what `reads` says.
    Answer {
        number: RequestNumber,
        began: Time,
        reads: Reads,
    },
    /// The answer of this request, a caret key's pass's read: a command
    /// that joins ends it.
    CaretPass { number: RequestNumber, began: Time },
    /// Blocking work, begun at `began`, the work's own start.
    Work {
        number: RequestNumber,
        began: Time,
        deliver: Worked,
    },
    /// A timed wait, [`Cx::sleep`](crate::machinery::cx::Cx::sleep), NVDA's
    /// `time.sleep` on its main thread: the job stays the front, and only
    /// its timer's firing ends the wait, which `due` holds, so dropping the
    /// job drops the timer. `slept_at` is the step it began sleeping, for
    /// its figure (ADR 0011, "Logging and latency").
    Sleep {
        due: Due,
        slept_at: Time,
        wake: Sender<()>,
    },
    /// To leave the front, paused, as its poll ends: set by its pause call
    /// alone, and taken by the reducer as the poll ends, before the entry
    /// goes back in the queue. The type does not keep it out of the queue,
    /// so the matches there name it, though it cannot occur.
    Paused { resume: Resume, runs: Pause },
}

impl Waits {
    /// What a job waits for once the request it awaited has its answer:
    /// nothing, its chain kept for its next request.
    pub(in crate::machinery) const fn answered(&self) -> Option<Self> {
        match *self {
            Self::Answer { began, .. } | Self::CaretPass { began, .. } => {
                Some(Self::Nothing { chain: Some(began) })
            }
            Self::Nothing { .. } | Self::Work { .. } | Self::Sleep { .. } | Self::Paused { .. } => {
                None
            }
        }
    }

    /// Takes the sleep the job sleeps, when its timer is `by`: when it began
    /// and what wakes the job, which then waits for nothing, its chain of
    /// requests ended.
    pub(in crate::machinery) fn take_sleep(
        &mut self,
        by: TimerNumber,
    ) -> Option<(Time, Sender<()>)> {
        match std::mem::replace(self, Self::Nothing { chain: None }) {
            Self::Sleep {
                due,
                slept_at,
                wake,
            } if due.timer() == by => Some((slept_at, wake)),
            waits @ (Self::Sleep { .. }
            | Self::Nothing { .. }
            | Self::Answer { .. }
            | Self::CaretPass { .. }
            | Self::Work { .. }
            | Self::Paused { .. }) => {
                *self = waits;
                None
            }
        }
    }

    /// Takes the blocking work the job awaits, with its number and its
    /// start, if `ends` says its number and when it began end it: the job
    /// then waits for nothing, and the caller hands the work's ending to
    /// what it gives.
    pub(in crate::machinery) fn take_work(
        &mut self,
        ends: impl Fn(RequestNumber, Time) -> bool,
    ) -> Option<(RequestNumber, Time, Worked)> {
        match std::mem::replace(self, Self::Nothing { chain: None }) {
            Self::Work {
                number,
                began,
                deliver,
            } if ends(number, began) => Some((number, began, deliver)),
            waits @ (Self::Work { .. }
            | Self::Nothing { .. }
            | Self::Answer { .. }
            | Self::CaretPass { .. }
            | Self::Sleep { .. }
            | Self::Paused { .. }) => {
                *self = waits;
                None
            }
        }
    }
}

impl std::fmt::Debug for Run {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self.waits {
            Waits::Nothing { .. } => "Run",
            Waits::Answer { .. } | Waits::CaretPass { .. } => "Run(awaits an answer)",
            Waits::Work { .. } => "Run(awaits blocking work)",
            Waits::Sleep { .. } => "Run(sleeps)",
            Waits::Paused { .. } => "Run(pauses)",
        })
    }
}

/// What a pause runs before its job goes on.
#[derive(Clone, Copy, Debug)]
pub(in crate::machinery) enum Pause {
    /// Every entry of the round: `Cx::drain(Drain::Flush)`.
    Round,
    /// Only the waiting results of this watch: the focus job's pump.
    Of(crate::machinery::focus::WatchPump),
}
