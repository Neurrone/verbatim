//! An entry of the queue: what it is as it arrives and as it waits, its task,
//! and what its job waits for.

use std::panic::Location;
use std::pin::Pin;
use std::sync::mpsc::Sender;
use std::task::{Context, Poll};

use verbatim_model::KeySeq;
use verbatim_protocol::cause::Cause;
use verbatim_protocol::peer::{RequestNumber, Time};

use crate::features::Job;
use crate::machinery::commands_and_events::job_kinds::Kind;
use crate::machinery::commands_and_events::keys::HeldKey;
use crate::machinery::cx::{Cx, Worked};
use crate::machinery::jobs::failure::GaveUp;
use crate::machinery::jobs::tickets::{Awaited, Due};
use crate::machinery::reducer::started::About;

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

impl Arrival {
    /// That of `job`, of no kind that others know and with nothing waiting for
    /// it, on the trace of `cause`.
    pub(in crate::machinery) const fn other(job: Job, cause: Cause) -> Self {
        Self {
            kind: Kind::Other,
            job,
            awaits: Awaiting::Nothing,
            cause,
        }
    }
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
    pub(in crate::machinery) fn is_result_of(&self, of: Awaited) -> bool {
        match self {
            Self::Result(result) => *result == of,
            Self::Nothing | Self::Key(_) => false,
        }
    }
}

/// An arrival as it waits in the queue.
#[derive(Debug)]
pub(crate) struct Waiting {
    /// The newest key press as it joined.
    pub(in crate::machinery) latest_key: KeySeq,
    pub(in crate::machinery) arrival: Arrival,
    /// The step that queued it.
    pub(in crate::machinery) joined: Time,
}

/// A job of [`Cx::run_ahead_after`](crate::machinery::cx::Cx::run_ahead_after)
/// whose time came, at the step of `ready`, which began its trace. It starts
/// with the newest key as it does, not as it was ready.
#[derive(Debug)]
pub(crate) struct Ahead {
    pub(in crate::machinery) job: Job,
    pub(in crate::machinery) cause: Cause,
    pub(in crate::machinery) ready: Time,
}

/// What the running job waits for. A chain of requests has one due time,
/// counted from its start (ADR 0003); another kind of wait ends the chain
/// (Claude, 2026-12-04).
pub(crate) enum Outside {
    /// The answer of this request.
    Answer(RequestNumber),
    /// The answer of this request, a caret key's pass's read: a command
    /// that joins ends it.
    CaretPass(RequestNumber),
    /// Blocking work, and what hands the job its ending.
    Work(RequestNumber, Worked),
    /// A timed wait, [`Cx::sleep`](crate::machinery::cx::Cx::sleep), NVDA's
    /// `time.sleep` on its main thread: the job stays the front, and only
    /// its timer's firing ends the wait, which the due holds, so dropping the
    /// job drops the timer. The sender wakes it.
    Sleep(Due, Sender<()>),
}

impl Outside {
    /// The request whose answer it is.
    pub(in crate::machinery) const fn request(&self) -> Option<RequestNumber> {
        match self {
            Self::Answer(number) | Self::CaretPass(number) => Some(*number),
            Self::Work(..) | Self::Sleep(..) => None,
        }
    }

    /// Whether the job's next request goes on with the chain this is of.
    pub(in crate::machinery) const fn is_of_a_chain(&self) -> bool {
        self.request().is_some()
    }
}

impl std::fmt::Debug for Outside {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(match self {
            Self::Answer(_) | Self::CaretPass(_) => "an answer",
            Self::Work(..) => "blocking work",
            Self::Sleep(..) => "a sleep",
        })
    }
}
