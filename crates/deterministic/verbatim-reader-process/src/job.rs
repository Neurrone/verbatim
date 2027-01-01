//! The jobs a root gives its workers, one at a time, what each gave, and a worker's
//! turn, the one body the live worker's thread and the replay
//! both run: what a worker does with each message the root sends it
//! ([`Serving::take`]), and what it tells the root of a job. The live loop
//! keeps its channel and, as each side does, says how a panic is caught
//! ([`Catch`]); the rules are here alone (Dickson, 2026-12-21).
//!
//! Every worker runs a batch's steps and releases; the jobs only one reader gives are
//! its role's ([`Role`]).
//!
//! A panic in a job answers `Item::Panicked`, the worker's one word for that
//! job, and the worker then takes nothing but its end
//! (`books/dev/src/explanation/design/containment.md`, "A panic in a reader").

use std::fmt::Debug;
use std::sync::Arc;

use serde::de::IgnoredAny;
use verbatim_log::{self as log, Category, SpanKind};
use verbatim_model::TraceId;
use verbatim_protocol::peer::{Id, Time, Worked};
use verbatim_rule_types::{RulesGeneration, WindowRules};

use crate::crew::WorkerId;
use crate::role::{Hears, Role};
use crate::shell::Item;
use verbatim_reading::arena::Names;
use verbatim_reading::platform::{Apis, Opens, Platform, UnopenedElement};
use verbatim_reading::run::Run;
use verbatim_reading::saved::{Saved, SavesObjects, Unsaved};
use verbatim_reading::worker::{Opening, Progress, Worker};

/// A job of a reader whose role is `M`.
#[derive(serde::Serialize, Debug)]
pub enum Job<E: Debug, M: Role<E>> {
    /// Run a batch's next steps.
    Steps(Run),
    /// A job only this reader gives.
    Own(M::Job),
    /// Release the worker's objects, and elements no worker keeps.
    Release(Vec<Id>, Vec<UnopenedElement<E>>),
}

impl<E: Debug, M: Role<E>> Job<E, M> {
    /// The trace it is run for, `None` for a release, which may be of
    /// several.
    #[must_use]
    pub fn trace(&self) -> Option<TraceId> {
        match self {
            Self::Steps(run) => Some(run.trace),
            Self::Own(own) => Some(M::trace(own)),
            Self::Release(..) => None,
        }
    }

    /// Runs it on `worker`, which is lent `names`. A hung call never returns from
    /// it. Every element lent for it, and every element it releases, is opened here and
    /// is let go here, as the last reference to one may be, and that calls its
    /// application.
    pub fn run<P: Apis<Element = E>>(self, worker: &mut Worker<P>, names: Names<E>) -> Outcome<E, M>
    where
        E: Clone,
    {
        let outcome = match self {
            Self::Steps(run) => worker.steps(run, &names).into(),
            Self::Own(own) => M::run(worker, own, &names),
            Self::Release(ids, elements) => {
                worker.release(&ids, elements);
                Outcome::Done
            }
        };
        for lent in names.into_values() {
            drop(lent.into_element().open(worker.may_block()));
        }
        outcome
    }
}

/// The jobs only an outpost gives.
#[derive(serde::Serialize, Debug)]
pub enum OutpostJob {
    /// Find what a follow registers on, which the registration thread
    /// registers ([`crate::registration`]).
    Open(Opening),
}

/// What a job of a reader whose role is `M` gave.
#[derive(serde::Serialize, serde::Deserialize, Debug)]
#[serde(bound(
    serialize = "M::Done: serde::Serialize",
    deserialize = "M::Done: serde::de::DeserializeOwned"
))]
pub enum Outcome<E: Debug, M: Role<E>> {
    /// A batch, some steps further on.
    Ran(Run<RulesGeneration>),
    /// What a job only this reader gives gave.
    Own(M::Done),
    /// Nothing to tell.
    Done,
    /// A batch stopped at a call its worker's gate refused, since the
    /// worker was abandoned: no step answers the refusal, and the crew
    /// drops an abandoned worker's outcome. A live worker's is a defect,
    /// whose steps still to run the crew fails.
    Abandoned(Run<RulesGeneration>),
}

/// A live worker's outcome as the crew passes it on to its role: a refusal
/// never leaves the crew ([`Outcome::Abandoned`]).
#[derive(Debug)]
pub enum Completed<E: Debug, M: Role<E>> {
    /// A batch, some steps further on, with the rules it judges by, as its
    /// worker was given it.
    Ran(Box<Run<RulesGeneration>>, Option<Arc<WindowRules>>),
    /// What a job only this reader gives gave.
    Own(M::Done),
    /// Nothing to tell.
    Done,
}

impl<E: Debug, M: Role<E>> Outcome<E, M> {
    /// The trace its job was run for, `None` for a release.
    pub(crate) fn trace(&self) -> Option<TraceId> {
        match self {
            Self::Ran(run) | Self::Abandoned(run) => Some(run.trace),
            Self::Own(done) => Some(M::trace_of(done)),
            Self::Done => None,
        }
    }

    /// Lets go of what it holds, on its worker's thread, as an abandoned
    /// worker's outcome is let go at its end.
    pub fn let_go(self, may_block: &impl Opens<E>) {
        match self {
            Self::Ran(_) | Self::Done | Self::Abandoned(_) => {}
            Self::Own(done) => M::let_go(done, may_block),
        }
    }
}

impl<E: Debug, M: Role<E>> From<Progress> for Outcome<E, M> {
    fn from(progress: Progress) -> Self {
        match progress {
            Progress::Ran(run) => Self::Ran(run),
            Progress::Abandoned(run) => Self::Abandoned(run),
        }
    }
}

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
/// [`Serving::take`] opens it, so no side has a rule of its own.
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
    #[serde(serialize_with = "verbatim_reading::arena::names_as_pairs")] pub(crate) Names<E>,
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
    let outcome = job.run(worker, names);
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

#[cfg(test)]
mod tests {
    use verbatim_model::objects::FollowGroup;
    use verbatim_protocol::peer::fixtures::{TRACE, request, window};
    use verbatim_protocol::peer::{Follow, FromOutpost, Id, Keeper, ReaderRef};
    use verbatim_windows_calls::api::{GivenAnswers, Replayed};
    use verbatim_windows_calls::object::ObjectId;

    use super::{Job, Names, Outcome, OutpostJob};
    use crate::crew::WorkerId;
    use verbatim_reading::arena::{Lent, ReadIn};
    use verbatim_reading::platform::{Platform, ReadsBy, ReplayMayBlock, Runs, UnopenedElement};
    use verbatim_reading::run::AnswerPrograms;
    use verbatim_reading::worker::{Opening, Worker};

    /// An element that fails its test if it is dropped unopened.
    fn element(id: &str) -> UnopenedElement<ObjectId> {
        let id = id.parse().expect("an object id");
        UnopenedElement::straying(id, |id| panic!("{id} was dropped unopened"))
    }

    /// Runs `job` on a worker that keeps nothing and whose every call is a miss, lent
    /// one element.
    fn ran(job: Job<ObjectId, FromOutpost>) -> Outcome<ObjectId, FromOutpost> {
        let api = Replayed::new(GivenAnswers::default());
        let platform = Platform::new(api, Runs::Outpost(ReadsBy::Calls));
        let mut worker = Worker::new(WorkerId::mint(0), platform, ReplayMayBlock);
        let lent = Lent::of_kept(element("o1.1"), &ReadIn::of_test(window(7)));
        let names = Names::from([(Id::mint(Keeper::Root, 0), lent)]);
        job.run(&mut worker, names)
    }

    /// A release tells nothing, and opens every element it is given and every one
    /// lent for it, so that the last reference to none is let go of unopened.
    #[test]
    fn a_release_opens_what_it_is_given_and_lent_and_tells_nothing() {
        let released = ran(Job::Release(Vec::new(), vec![element("o1.2")]));
        assert!(matches!(released, Outcome::Done), "{released:?}");
    }

    /// An outpost's own job gives what its opening found, by its follow's request.
    #[test]
    fn an_opening_gives_what_it_opened() {
        let gone = ReaderRef::sent(Id::mint(Keeper::Root, 9), Some(window(7)));
        let follow = Follow::fixture(&gone, FollowGroup::Base);
        let opening = Opening::new(request(6), follow, TRACE, AnswerPrograms::default());
        let opened = ran(Job::Own(OutpostJob::Open(opening)));
        let Outcome::Own(opened) = opened else {
            panic!("an opening gives what it opened: {opened:?}");
        };
        assert_eq!(opened.number, request(6));
        assert!(opened.opened.is_err(), "{opened:?}");
    }
}
