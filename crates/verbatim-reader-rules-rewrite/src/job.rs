//! A worker's turn, the one body the live worker's thread and the replay
//! both run: what a worker does with each message the root sends it
//! ([`Serving::take`]), and what it tells the root of a job. The live loop
//! keeps its channel and, as each side does, says how a panic is caught
//! ([`Catch`]); the rules are here alone (Dickson, 2026-12-21).
//!
//! A panic in a job answers `Item::Panicked`, the worker's one word for that
//! job, and the worker then takes nothing but its end (containment's design,
//! section 1.3).

use std::fmt::Debug;

use serde::de::IgnoredAny;
use verbatim_log::{self as log, Category, SpanKind};
use verbatim_protocol::peer::{Time, Worked};

use crate::arena::Names;
use crate::crew::WorkerId;
use crate::platform::{Apis, Platform};
use crate::role::{Hears, Role};
use crate::saved::{Saved, SavesObjects, Unsaved};
use crate::shell::Item;
use crate::worker::{Job, Outcome, Worker};

/// What a root sends a worker, the one list of its kinds: a job, `J`, or
/// the end, with the outcome the root lets go of there, `O`.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub enum Message<J, O> {
    /// A job.
    Job(J),
    /// The end.
    End(O),
}

/// What the root sends a worker, as its `send` line holds it. Only
/// [`Serving::take`] opens it, so no side has a rule of its own:
///
/// ```compile_fail,E0616
/// use verbatim_reader_rules_rewrite::job::ToWorker;
/// fn opened<E: std::fmt::Debug, M: verbatim_reader_rules_rewrite::role::Role<E>>(
///     message: ToWorker<E, M>,
/// ) {
///     let _ = message.0;
/// }
/// ```
#[derive(Debug, serde::Serialize)]
#[serde(
    transparent,
    bound(serialize = "E: serde::Serialize, Job<E, M>: serde::Serialize, \
                       Outcome<E, M>: serde::Serialize")
)]
pub struct ToWorker<E: Debug, M: Role<E>>(
    pub(crate) Message<Lent<E, M>, Outcome<E, M>>,
    /// The worker, which its line's route names.
    #[serde(skip)]
    WorkerId,
);

impl<E: Debug, M: Role<E>> ToWorker<E, M> {
    /// `job` for worker `to`, with the elements `names` lent for it.
    pub const fn job(to: WorkerId, job: Job<E, M>, names: Names<E>) -> Self {
        Self(Message::Job(Lent(job, names)), to)
    }

    /// The end of worker `to`, with the outcome the root lets go of.
    pub const fn end(to: WorkerId, outcome: Outcome<E, M>) -> Self {
        Self(Message::End(outcome), to)
    }

    /// The worker it goes to.
    pub(crate) const fn worker(&self) -> WorkerId {
        self.1
    }
}

/// What a root sends a worker, its job or its end.
impl<E: Debug, M: Role<E>> verbatim_windows_calls::api::HandOff for ToWorker<E, M>
where
    Self: serde::Serialize,
{
    fn route(&self) -> verbatim_windows_calls::api::route::Route {
        verbatim_windows_calls::api::route::Route::RootToWorker(self.worker().get())
    }
}

/// Which [`Message`] a recorded `send` holds, read from its content.
pub type ToWorkerKind = Message<IgnoredAny, IgnoredAny>;

/// A job, with the elements lent for it.
#[derive(Debug, serde::Serialize)]
#[serde(bound(serialize = "E: serde::Serialize, Job<E, M>: serde::Serialize"))]
pub(crate) struct Lent<E: Debug, M: Role<E>>(
    pub(crate) Job<E, M>,
    #[serde(serialize_with = "crate::arena::names_as_pairs")] pub(crate) Names<E>,
);

/// What a worker did with a message.
#[derive(Debug)]
#[must_use = "what it tells the root is handed on"]
#[expect(
    clippy::large_enum_variant,
    reason = "each is made once a job, and moved into the inbox's item"
)]
pub enum Taken<E: Debug, M: Hears<E>> {
    /// It ran a job, or panicked in it: the item to hand the root.
    Told(Item<E, M>),
    /// A job sent after its panic, which only a defect does: let go here.
    LetGo,
    /// Its end: it takes nothing more.
    Ended,
}

/// A job or a registration item unwound, its panic told by the side that caught it.
#[derive(Clone, Copy, Debug)]
pub struct Unwound;

/// How a job's or a registration item's panic is caught: live, by the thread's catch; in the replay,
/// as the recording says.
pub trait Catch {
    /// Runs `run`, a worker's job or an item of the registration thread's.
    ///
    /// # Errors
    ///
    /// It panicked.
    fn catch<T>(self, run: impl FnOnce() -> T) -> Result<T, Unwound>;
}

/// Only in the replay: a job stopped at a clock read the recording lacks,
/// with what it held, given back since it may hold elements.
#[derive(Debug)]
pub struct Unread<M, L> {
    /// The miss, which its source lists.
    pub miss: M,
    /// What the job held.
    pub left: Box<L>,
}

/// What a job stopped at a clock read held.
#[derive(Debug)]
pub enum Held<E: Debug, M: Role<E>> {
    /// The job, not run.
    Job(Job<E, M>, Names<E>),
    /// What it gave.
    Outcome(Outcome<E, M>),
}

/// How a worker's take ends: what it did, or, only in the replay, a clock
/// read missed.
pub type Took<E, Miss, M> = Result<Taken<E, M>, Unread<Miss, Held<E, M>>>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum State {
    /// It runs the jobs it is sent.
    Running,
    /// A job of its unwound: its state is not trusted, and it takes only its
    /// end.
    Unwound,
}

/// A worker as its thread serves it.
#[derive(Debug)]
pub struct Serving<P: Apis> {
    id: WorkerId,
    worker: Worker<P>,
    state: State,
}

impl<P: Apis> Serving<P> {
    /// `worker`, which is worker `id`, before its first message.
    #[must_use]
    pub const fn new(id: WorkerId, worker: Worker<P>) -> Self {
        Self {
            id,
            worker,
            state: State::Running,
        }
    }

    /// Takes a message of the root's. Its calls, its two clock reads among
    /// them, are made in the turn the message opened.
    ///
    /// # Errors
    ///
    /// Only in the replay: a clock read of the job's that the recording
    /// lacks.
    pub fn take<M: Hears<P::Element>>(
        &mut self,
        message: ToWorker<P::Element, M>,
        catch: impl Catch,
    ) -> Took<P::Element, P::Miss, M> {
        match (message.0, self.state) {
            // What the root lets go of is released here, off its thread.
            (Message::End(outcome), State::Running | State::Unwound) => {
                outcome.let_go(self.worker.may_block());
                Ok(Taken::Ended)
            }
            (Message::Job(Lent(job, names)), State::Unwound) => {
                drop((job, names));
                Ok(Taken::LetGo)
            }
            (Message::Job(Lent(job, names)), State::Running) => {
                let (id, worker) = (self.id, &mut self.worker);
                let trace = job.trace();
                let ran = catch.catch(|| {
                    log::under(SpanKind::Job, trace, || timed_run(id, worker, job, names))
                });
                let Ok(ran) = ran else {
                    self.state = State::Unwound;
                    return Ok(Taken::Told(Item::Panicked(id)));
                };
                let (outcome, figures) = ran?;
                Ok(Taken::Told(Item::Completed(id, outcome, figures)))
            }
        }
    }

    /// The id of each object it keeps, which the leak check of a replay asks.
    #[cfg(feature = "replay")]
    pub(crate) fn ids(&self) -> impl Iterator<Item = verbatim_protocol::peer::Id> {
        self.worker.ids()
    }

    /// Ends the worker, as [`Worker::end`] does.
    pub fn end(self) -> Platform<P> {
        self.worker.end()
    }
}

impl<P: SavesObjects> Serving<P> {
    /// Its part, as [`Worker::checkpoint`] makes it; none once a job of its
    /// unwound, as its state is not trusted.
    ///
    /// # Errors
    ///
    /// As [`Worker::checkpoint`].
    #[must_use]
    pub fn checkpoint(&self) -> Option<Result<Saved, Unsaved>> {
        match self.state {
            State::Running => Some(self.worker.checkpoint()),
            State::Unwound => None,
        }
    }
}

/// A job's outcome and figures, or, only in the replay, a clock read missed.
type Ran<E, Miss, M> = Result<(Outcome<E, M>, Worked), Unread<Miss, Held<E, M>>>;

/// Runs a job, and gives its outcome with its figures, which are the root's
/// input: when it began and ended on the run's clock, and the calls its
/// platform's gate let through.
fn timed_run<P: Apis, M: Role<P::Element>>(
    id: WorkerId,
    worker: &mut Worker<P>,
    job: Job<P::Element, M>,
    names: Names<P::Element>,
) -> Ran<P::Element, P::Miss, M> {
    let began = match worker.platform.now() {
        Ok(began) => began,
        Err(miss) => {
            let left = Box::new(Held::Job(job, names));
            return Err(Unread { miss, left });
        }
    };
    let outcome = worker.run(job, names);
    let counts = worker.platform.take_counts();
    let ended = match worker.platform.now() {
        Ok(ended) => ended,
        Err(miss) => {
            let left = Box::new(Held::Outcome(outcome));
            return Err(Unread { miss, left });
        }
    };
    log::debug!(Category::Processes, worker = id.get(), ?counts, "a job ran");
    Ok((outcome, figures(began, ended, counts.total())))
}

/// A job's figures from two readings of the run's clock on its thread, so
/// the second is never the earlier.
#[expect(
    clippy::expect_used,
    reason = "the run's clock is the performance counter, which never goes back (Microsoft's \
              QueryPerformanceCounter documentation), its reading saturates at its last \
              value, and the replay's source gives no reading of a recording's that goes back"
)]
fn figures(began: Time, ended: Time, calls: u32) -> Worked {
    Worked::between(began, ended, calls).expect("the run's clock never goes back")
}
