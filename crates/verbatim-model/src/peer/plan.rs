//! How Core writes a batch and reads its answers: a [`Plan`] of typed
//! steps, each read back through the [`Handle`] adding it gave
//! (`docs/design/rewrite/design.md`, "Parsing at the boundary").

use std::any::Any;
use std::convert::Infallible;
use std::fmt;
use std::marker::PhantomData;
use std::sync::Arc;

use super::batch::{
    self, BatchStep, Condition, Done, Following, Malformed, Missing, Point, PointOf, Results,
    StepOutcome, StepPlace, StepRefusal, Subject,
};
use super::message::{EndReason, Refusal, RequestNumber};
use super::step::{Follow, Step, UpdateFollow};
use crate::request::NodeWindow;

/// Why a whole request has no result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unanswered {
    /// The peer refused it, or its answer did not parse.
    Refused(Refusal),
    /// What it names is gone.
    NotThere,
    /// The application did not respond.
    NotResponding,
    /// It ended with no answer.
    Ended(EndReason),
}

crate::names_no_ids!(Unanswered);

/// Why one step has no answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepMiss {
    /// It was refused.
    Refused(StepRefusal),
    /// What it names is not there.
    NotThere(Missing),
    /// A call failed.
    Failed,
    /// It was not run.
    Skipped,
    /// The handle is another plan's, a defect of the job's.
    OtherPlan,
}

/// Parses one step's answer into its own type.
type ParseStep = fn(Done) -> Result<Box<dyn Any + Send>, Malformed>;

/// What tells one plan from another.
type PlanMark = Arc<()>;

/// A batch being written.
#[derive(Debug, Default)]
pub struct Plan {
    mark: PlanMark,
    steps: Vec<BatchStep>,
    parse: Vec<ParseStep>,
    window: Option<NodeWindow>,
}

/// A step's answer, to be read once from its plan's answers; until then, a
/// name later steps have for it.
pub struct Handle<S> {
    mark: PlanMark,
    place: usize,
    step: PhantomData<fn() -> S>,
}

impl<S> fmt::Debug for Handle<S> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "step {}", self.place)
    }
}

fn parse_boxed<S: Step>(done: Done) -> Result<Box<dyn Any + Send>, Malformed> {
    let answer: Box<dyn Any + Send> = Box::new(S::parse(done)?);
    Ok(answer)
}

impl Plan {
    /// An empty plan.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Names the window the plan is judged by, when no id it names has one.
    pub fn in_window(&mut self, window: NodeWindow) {
        self.window = Some(window);
    }

    /// How a later step names the step of `handle`. Another plan's handle
    /// names no step, as one past the longest plan does, so that the plan is
    /// refused whole when it is sent ([`batch::Batch::new`]).
    #[must_use]
    pub fn place<S>(&self, handle: &Handle<S>) -> StepPlace {
        let own = Arc::ptr_eq(&self.mark, &handle.mark);
        let place = u8::try_from(handle.place).ok().filter(|_place| own);
        StepPlace(place.unwrap_or(u8::MAX))
    }

    /// What the step of `handle` answers, as a later step's subject.
    #[must_use]
    pub fn result<S>(&self, handle: &Handle<S>) -> Subject {
        Subject::Result(self.place(handle))
    }

    /// A point of what the step of `handle` answers.
    #[must_use]
    pub fn point<S>(&self, handle: &Handle<S>, of: PointOf) -> Point {
        Point::Of(self.place(handle), of)
    }

    /// Adds `step`.
    pub fn add<S: Step>(&mut self, step: S) -> Handle<S> {
        self.add_when(step, None)
    }

    /// Adds `step`, run only when `condition` holds.
    pub fn add_if<S: Step>(&mut self, step: S, condition: Condition) -> Handle<S> {
        self.add_when(step, Some(condition))
    }

    fn add_when<S: Step>(&mut self, step: S, when: Option<Condition>) -> Handle<S> {
        let place = self.steps.len();
        self.steps.push(BatchStep {
            op: step.op(),
            when,
        });
        self.parse.push(parse_boxed::<S>);
        Handle {
            mark: Arc::clone(&self.mark),
            place,
            step: PhantomData,
        }
    }
}

/// Told when a job reads answers through another plan's handle, a defect of
/// the job's.
pub type Misread = Box<dyn Fn() + Send>;

/// A plan's answers.
pub struct Answers {
    mark: PlanMark,
    number: RequestNumber,
    steps: Vec<Option<Result<Box<dyn Any + Send>, StepMiss>>>,
    misread: Misread,
}

impl fmt::Debug for Answers {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "Answers({})", self.number.0)
    }
}

impl Answers {
    /// The answer of `handle`'s step, or why it has none.
    ///
    /// # Errors
    ///
    /// Why it has none.
    pub fn get<S: Step>(&mut self, handle: Handle<S>) -> Result<S::Answer, StepMiss> {
        let Handle { mark, place, .. } = handle;
        let own = Arc::ptr_eq(&self.mark, &mark);
        // A plan's handle names one step of it, of its own type, and is
        // used up here: only another plan's finds nothing.
        let found = self.steps.get_mut(place).filter(|_step| own);
        let answer = match found.and_then(Option::take) {
            Some(answer) => answer?.downcast().ok(),
            None => None,
        };
        answer.map(|answer| *answer).ok_or_else(|| {
            (self.misread)();
            StepMiss::OtherPlan
        })
    }

    /// The request they answer, under which its ids are kept.
    #[must_use]
    pub const fn number(&self) -> RequestNumber {
        self.number
    }
}

/// Parses a request's result into its answer.
pub type Parse<A> = Box<dyn FnOnce(RequestNumber, Results, Misread) -> Result<A, Malformed> + Send>;

/// What a request asks, ready to be sent.
pub struct Prepared<A> {
    /// The steps.
    pub steps: Vec<BatchStep>,
    /// The window it is judged by, when no id it names has one.
    pub window: Option<NodeWindow>,
    /// The parse of its result.
    pub parse: Parse<A>,
}

impl<A> fmt::Debug for Prepared<A> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.steps.fmt(formatter)
    }
}

/// Where a request's answer comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EndsAt {
    /// Its batch's one `Final`.
    Batch,
    /// The ending of the follow it opens.
    Follow,
}

/// What a request can ask: a [`Plan`], one lone step, or a [`Follow`].
pub trait Asks: Sized {
    /// Its answer.
    type Answer: Send + 'static;
    /// Where its answer comes from.
    const ENDS_AT: EndsAt;

    /// The request, with `opens` the number of the follow it opens, if it
    /// opens one.
    fn prepare(self, opens: RequestNumber) -> Prepared<Self::Answer>;
}

/// What a job may wait for: a request that ends with its batch. A follow
/// does not, since the wait would last as long as it.
pub trait OneShot: Asks {}

/// A step's outcome as its answer or its miss.
fn outcome<T>(
    outcome: StepOutcome,
    parse: impl FnOnce(Done) -> Result<T, Malformed>,
) -> Result<Result<T, StepMiss>, Malformed> {
    Ok(Err(match outcome {
        StepOutcome::Done(done) => return parse(done).map(Ok),
        StepOutcome::Refused(refusal) => StepMiss::Refused(refusal),
        StepOutcome::NotThere(missing) => StepMiss::NotThere(missing),
        StepOutcome::Failed => StepMiss::Failed,
        StepOutcome::Skipped => StepMiss::Skipped,
    }))
}

impl Asks for Plan {
    type Answer = Answers;
    const ENDS_AT: EndsAt = EndsAt::Batch;

    fn prepare(self, _opens: RequestNumber) -> Prepared<Answers> {
        let Self {
            mark,
            steps,
            parse,
            window,
        } = self;
        Prepared {
            steps,
            window,
            parse: Box::new(move |number, results, misread| {
                if results.steps.len() != parse.len() {
                    return Err(Malformed::StepCount);
                }
                let steps = results.steps.into_iter().zip(parse);
                Ok(Answers {
                    mark,
                    number,
                    steps: steps
                        .map(|(step, parse)| outcome(step, parse).map(Some))
                        .collect::<Result<_, _>>()?,
                    misread,
                })
            }),
        }
    }
}

impl OneShot for Plan {}

/// The one step of a lone step's result.
fn lone(results: Results) -> Result<StepOutcome, Malformed> {
    match <[StepOutcome; 1]>::try_from(results.steps) {
        Ok([step]) => Ok(step),
        Err(_steps) => Err(Malformed::StepCount),
    }
}

impl<S: Step> Asks for S {
    type Answer = Result<S::Answer, StepMiss>;
    const ENDS_AT: EndsAt = EndsAt::Batch;

    fn prepare(self, _opens: RequestNumber) -> Prepared<Self::Answer> {
        Prepared {
            steps: vec![BatchStep {
                op: self.op(),
                when: None,
            }],
            window: None,
            parse: Box::new(|_number, results, _misread| outcome(lone(results)?, S::parse)),
        }
    }
}

impl<S: Step> OneShot for S {}

/// The one step of a follow's batch.
fn follow(number: RequestNumber, of: batch::Followed) -> Vec<BatchStep> {
    vec![BatchStep {
        op: batch::Follow { number, of }.into(),
        when: None,
    }]
}

impl Asks for Follow {
    /// A follow has no result: it only ends.
    type Answer = Infallible;
    const ENDS_AT: EndsAt = EndsAt::Follow;

    fn prepare(self, opens: RequestNumber) -> Prepared<Infallible> {
        Prepared {
            steps: follow(opens, self.into_followed()),
            window: None,
            parse: Box::new(|_number, _results, _misread| Err(Malformed::Kind)),
        }
    }
}

impl Asks for UpdateFollow {
    type Answer = Result<(), StepMiss>;
    const ENDS_AT: EndsAt = EndsAt::Batch;

    fn prepare(self, opens: RequestNumber) -> Prepared<Self::Answer> {
        Prepared {
            steps: follow(opens, self.0),
            window: None,
            parse: Box::new(|_number, results, _misread| {
                outcome(lone(results)?, |done| match done {
                    Done::Follow(Following::Updated) => Ok(()),
                    _ => Err(Malformed::Kind),
                })
            }),
        }
    }
}

impl OneShot for UpdateFollow {}
