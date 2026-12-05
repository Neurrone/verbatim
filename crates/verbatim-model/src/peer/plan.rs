//! How Core writes a batch and reads its answers: a [`Plan`] of typed
//! steps, each read back through the [`Handle`] adding it gave
//! (`docs/design/rewrite/design.md`, "Parsing at the boundary").

use std::any::Any;
use std::fmt;
use std::marker::PhantomData;
use std::sync::Arc;

use super::batch::{
    BatchStep, Condition, Holds, Known, Malformed, Point, PointOf, Results, StepOutcome, StepPlace,
    StepRefusal, Subject,
};
use super::ids::{IdRef, Token};
use super::message::AbortedBy;
use super::set::PropertySet;
use super::step::sealed::Sealed;
use super::step::{Ancestors, CaretWatch, Heard, If, Read, Step, WaitForCaret};

/// Why a question, a step of one, or anything else a job waits for or sends
/// has no answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoAnswer {
    /// What it names is gone, or names the answer of a step that was not run.
    NotThere,
    /// The application did not respond.
    NotResponding,
    /// A call or the work failed.
    Failed,
    /// The user left what it was about, and it held up something newer.
    Left,
    /// What was asked cannot do it.
    Unsupported,
    /// Its subject has no text.
    NoText,
    /// The text has no such unit.
    NoSuchUnit,
    /// A point lies outside the text.
    OutsideText,
    /// The question or its answer broke the protocol, or a job read it through
    /// another plan's handle.
    Malformed,
    /// Its reader ended.
    ReaderEnded,
    /// What a record watched is gone, or could not be watched.
    WatchEnded,
    /// A command that waits ended its caret watch.
    CommandWaiting,
    /// A focus that waits ended its caret watch.
    FocusWaiting,
    /// The job's key was sent before it could ask what the key does.
    KeySent,
    /// The job's key will never be sent.
    KeyNeverSent,
}

impl From<AbortedBy> for NoAnswer {
    fn from(by: AbortedBy) -> Self {
        match by {
            AbortedBy::Command => Self::CommandWaiting,
            AbortedBy::Focus => Self::FocusWaiting,
        }
    }
}

impl From<StepRefusal> for NoAnswer {
    fn from(refusal: StepRefusal) -> Self {
        match refusal {
            StepRefusal::NoText => Self::NoText,
            StepRefusal::NoSuchUnit => Self::NoSuchUnit,
            StepRefusal::Unsupported => Self::Unsupported,
            StepRefusal::OutsideText => Self::OutsideText,
        }
    }
}

/// A step's answer, of its own type, or why it has none.
type Parsed = Result<Box<dyn Any + Send>, NoAnswer>;

/// Parses one step's outcome, given why the step its condition tests has no
/// answer, if it has none.
type ParseStep = fn(StepOutcome, Option<NoAnswer>) -> Result<Parsed, Malformed>;

/// What tells one plan from another.
type PlanMark = Arc<()>;

/// A batch being written.
#[derive(Debug, Default)]
pub struct Plan {
    mark: PlanMark,
    steps: Vec<BatchStep>,
    /// Each step's parse, with the step its condition tests.
    parse: Vec<(ParseStep, Option<StepPlace>)>,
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

fn parse_boxed<S: Step>(step: StepOutcome, tested: Option<NoAnswer>) -> Result<Parsed, Malformed> {
    let answer = outcome::<S>(step, tested)?;
    Ok(answer.map(|answer| -> Box<dyn Any + Send> { Box::new(answer) }))
}

impl Plan {
    /// An empty plan.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// How a later step names the step of `handle`. Another plan's handle
    /// names no step, as one past the longest plan does, so that the plan is
    /// refused whole when it is sent ([`Batch::new`](super::batch::Batch::new)).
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

    /// Adds `step`, run only when `condition` holds: it answers `None` when
    /// that does not. A step that names its answer needs the same condition.
    pub fn add_if<S: Step>(&mut self, step: S, condition: Condition) -> Handle<If<S>> {
        self.add_when(If(step), Some(condition))
    }

    fn add_when<S: Step>(&mut self, step: S, when: Option<Condition>) -> Handle<S> {
        let place = self.steps.len();
        let tested = when.as_ref().and_then(|when| match when.test {
            Holds::Step { on, .. } => Some(on),
            // One that compares points is refused with its own step.
            Holds::NotAfter { .. } => None,
        });
        self.steps.push(BatchStep {
            op: step.op(),
            when,
        });
        self.parse.push((parse_boxed::<S>, tested));
        Handle {
            mark: Arc::clone(&self.mark),
            place,
            step: PhantomData,
        }
    }
}

/// A question about what the job's key does: a watch for the key's effect on
/// the caret, and the reads that follow it. Only the call that sends the key
/// takes one.
#[derive(Debug)]
pub struct AfterKey(Plan);

impl AfterKey {
    /// The question that begins with `watch`.
    #[must_use]
    pub fn new(watch: WaitForCaret) -> (Self, Handle<CaretWatch>) {
        let mut plan = Plan::new();
        let watch = plan.add(CaretWatch(watch));
        (Self(plan), watch)
    }

    /// Adds `step` behind the watch, as [`Plan::add`] does.
    pub fn add<S: Step>(&mut self, step: S) -> Handle<S> {
        self.0.add(step)
    }

    /// Adds `step` behind the watch, as [`Plan::add_if`] does.
    pub fn add_if<S: Step>(&mut self, step: S, condition: Condition) -> Handle<If<S>> {
        self.0.add_if(step, condition)
    }

    /// How a later step names the step of `handle`.
    #[must_use]
    pub fn place<S>(&self, handle: &Handle<S>) -> StepPlace {
        self.0.place(handle)
    }

    /// The request.
    #[must_use]
    pub fn prepare(self) -> Prepared<Answers> {
        self.0.prepare()
    }
}

/// Told when a job reads answers through another plan's handle, a defect of
/// the job's.
pub type Misread = Box<dyn Fn() + Send>;

/// A plan's answers.
pub struct Answers {
    mark: PlanMark,
    steps: Vec<Option<Parsed>>,
    misread: Misread,
}

impl fmt::Debug for Answers {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{} answers", self.steps.len())
    }
}

impl Answers {
    /// The answer of `handle`'s step, or why it has none.
    ///
    /// # Errors
    ///
    /// Why it has none.
    pub fn get<S: Step>(&mut self, handle: Handle<S>) -> Result<S::Answer, NoAnswer> {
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
            NoAnswer::Malformed
        })
    }
}

/// Parses a request's result into its answer.
pub type Parse<A> =
    Box<dyn FnOnce(Results, Misread) -> Result<Result<A, NoAnswer>, Malformed> + Send>;

/// What a request asks, ready to be sent.
pub struct Prepared<A> {
    /// The steps.
    pub steps: Vec<BatchStep>,
    /// The parse of its result.
    pub parse: Parse<A>,
}

impl<A> fmt::Debug for Prepared<A> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.steps.fmt(formatter)
    }
}

/// What a request can ask: a [`Plan`] or one lone step. Nothing else is, as
/// with [`Step`]:
///
/// ```compile_fail
/// use verbatim_model::peer::Asks;
/// use verbatim_model::peer::plan::Prepared;
///
/// struct Mine(Prepared<()>);
///
/// impl Asks for Mine {
///     type Answer = ();
///
///     fn prepare(self) -> Prepared<()> {
///         self.0
///     }
/// }
/// ```
pub trait Asks: Sized + Sealed {
    /// Its answer.
    type Answer: Send + 'static;

    /// The request.
    fn prepare(self) -> Prepared<Self::Answer>;
}

/// A step's outcome as its answer or why it has none, which is that of the
/// step its condition tests, `tested`, when that is why it was not run.
fn outcome<S: Step>(
    outcome: StepOutcome,
    tested: Option<NoAnswer>,
) -> Result<Result<S::Answer, NoAnswer>, Malformed> {
    Ok(match outcome {
        StepOutcome::Done(done) => Ok(S::parse(done)?),
        StepOutcome::Refused(refusal) => Err(refusal.into()),
        StepOutcome::NotThere(_missing) => Err(NoAnswer::NotThere),
        StepOutcome::Failed => Err(NoAnswer::Failed),
        StepOutcome::Skipped => match tested {
            Some(why) => Err(why),
            None => S::skipped().ok_or(NoAnswer::NotThere),
        },
    })
}

impl Sealed for Plan {}

impl Asks for Plan {
    type Answer = Answers;

    fn prepare(self) -> Prepared<Answers> {
        let Self { mark, steps, parse } = self;
        Prepared {
            steps,
            parse: Box::new(move |results, misread| {
                if results.steps.len() != parse.len() {
                    return Err(Malformed::StepCount);
                }
                let mut steps: Vec<Option<Parsed>> = Vec::with_capacity(parse.len());
                for (step, (parse, tested)) in results.steps.into_iter().zip(parse) {
                    let tested = tested.and_then(|on| steps.get(usize::from(on.0))?.as_ref());
                    let tested = tested.and_then(|tested| tested.as_ref().err().copied());
                    steps.push(Some(parse(step, tested)?));
                }
                Ok(Ok(Answers {
                    mark,
                    steps,
                    misread,
                }))
            }),
        }
    }
}

/// The read of an event's element, which the reader that told the event keeps
/// as `token`, and of
/// its ancestors up to one of `until`, at most `depth` of them.
#[must_use]
pub fn of_event<S: PropertySet>(
    token: &IdRef<Token>,
    until: Vec<Known>,
    depth: u32,
) -> Prepared<Heard<S>> {
    let subject = || Subject::Token(token.clone());
    let mut plan = Plan::new();
    let element = plan.add(Read::<S>::of(subject()).with_node());
    let line = plan.add(Ancestors::<S> {
        subject: subject(),
        until,
        depth,
        set: PhantomData,
    });
    let Prepared { steps, parse } = plan.prepare();
    Prepared {
        steps,
        parse: Box::new(move |results, misread| {
            let got = parse(results, misread)?;
            Ok(got.and_then(|mut got| Ok(Heard::of(got.get(element)?, got.get(line)))))
        }),
    }
}

/// The one step of a lone step's result.
fn lone(results: Results) -> Result<StepOutcome, Malformed> {
    match <[StepOutcome; 1]>::try_from(results.steps) {
        Ok([step]) => Ok(step),
        Err(_steps) => Err(Malformed::StepCount),
    }
}

impl<S: Step> Asks for S {
    type Answer = S::Answer;

    fn prepare(self) -> Prepared<Self::Answer> {
        Prepared {
            steps: vec![BatchStep {
                op: self.op(),
                when: None,
            }],
            parse: Box::new(|results, _misread| outcome::<S>(lone(results)?, None)),
        }
    }
}
