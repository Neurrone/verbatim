//! How Core writes a batch and reads its answers: a [`Plan`] of typed
//! steps, each read back through the [`Handle`] adding it gave
//! (`docs/design/rewrite/design.md`, "Parsing at the boundary").

use std::any::Any;
use std::fmt;
use std::marker::PhantomData;
use std::sync::Arc;

use super::batch::{
    Batch, CaretWait, Guard, Known, Malformed, Op, Point, PointOf, Redirect, Results, Sealed,
    StepOutcome, StepPlace, Subject, Verdict, WindowOf,
};
use super::failure::{Failure, NotRead, StepFailed, Unanswered};
use super::ids::{IdRef, Token};
use super::set::PropertySet;
use super::step::sealed::Sealed as Closed;
use super::step::{Ancestors, CaretWatch, Found, Heard, If, Line, Read, Step, WaitForCaret};
use crate::request::MsaaIds;
use crate::{Backend, WindowHandle};

/// A step's answer, of its own type, or why it has none.
type Parsed = Result<Box<dyn Any + Send>, StepFailed>;

/// Parses one step's outcome, given why the step its condition tests has no
/// answer, if it has none.
type ParseStep = fn(StepOutcome, Option<StepFailed>) -> Result<Parsed, Malformed>;

/// What tells one plan from another.
type PlanMark = Arc<()>;

/// Why a handle names no step of a plan, so that a step naming it cannot be
/// written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoPlace {
    /// The handle is another plan's.
    OtherPlan,
    /// Its step is past the last place a step can have.
    PastLast,
}

/// A batch being written.
#[derive(Debug, Default)]
pub struct Plan {
    mark: PlanMark,
    steps: Vec<Op>,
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

fn parse_boxed<S: Step>(
    step: StepOutcome,
    tested: Option<StepFailed>,
) -> Result<Parsed, Malformed> {
    let answer = outcome::<S>(step, tested)?;
    Ok(answer.map(|answer| -> Box<dyn Any + Send> { Box::new(answer) }))
}

impl Plan {
    /// An empty plan.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// How a later step names the step of `handle`.
    ///
    /// # Errors
    ///
    /// [`NoPlace`] for another plan's handle, or one past the last place a
    /// step can have (`docs/design/protocol.md`, change 16).
    pub fn place<S>(&self, handle: &Handle<S>) -> Result<StepPlace, NoPlace> {
        if !Arc::ptr_eq(&self.mark, &handle.mark) {
            return Err(NoPlace::OtherPlan);
        }
        let place = u8::try_from(handle.place).map_err(|_past| NoPlace::PastLast)?;
        Ok(StepPlace(place))
    }

    /// What the step of `handle` answers, as a later step's subject.
    ///
    /// # Errors
    ///
    /// As [`place`](Self::place).
    pub fn result<S>(&self, handle: &Handle<S>) -> Result<Subject, NoPlace> {
        self.place(handle).map(Subject::Result)
    }

    /// A point of what the step of `handle` answers.
    ///
    /// # Errors
    ///
    /// As [`place`](Self::place).
    pub fn point<S>(&self, handle: &Handle<S>, of: PointOf) -> Result<Point, NoPlace> {
        self.place(handle).map(|place| Point::Of(place, of))
    }

    /// Adds `step`.
    pub fn add<S: Step>(&mut self, step: S) -> Handle<S> {
        self.add_when(step, None)
    }

    /// Adds `step`, run only when `condition`, of the kind its step takes,
    /// holds: it answers `None` when that does not. A step that names its
    /// answer needs the same condition.
    pub fn add_if<S: Step>(&mut self, step: S, condition: S::Condition) -> Handle<If<S>> {
        self.add_when(If(step), Some(condition))
    }

    fn add_when<S: Step>(&mut self, step: S, when: Option<S::Condition>) -> Handle<S> {
        // A place kept for a step written later is counted.
        let place = self.parse.len();
        let tested = when.as_ref().and_then(Guard::tested);
        self.steps.push(step.op(when));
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
/// takes one, and Core writes the watch's step at place 0, about the node it
/// watches, so the question names no subject for it.
#[derive(Debug)]
pub struct AfterKey {
    wait: CaretWait,
    /// The steps behind the watch, with place 0 kept for it.
    plan: Plan,
}

impl AfterKey {
    /// The question that begins with a watch that waits as `wait` says.
    #[must_use]
    pub fn new(wait: CaretWait) -> (Self, Handle<CaretWatch>) {
        let mut plan = Plan::new();
        plan.parse.push((parse_boxed::<CaretWatch>, None));
        let watch = Handle {
            mark: Arc::clone(&plan.mark),
            place: 0,
            step: PhantomData,
        };
        (Self { wait, plan }, watch)
    }

    /// Adds `step` behind the watch, as [`Plan::add`] does.
    pub fn add<S: Step>(&mut self, step: S) -> Handle<S> {
        self.plan.add(step)
    }

    /// Adds `step` behind the watch, as [`Plan::add_if`] does.
    pub fn add_if<S: Step>(&mut self, step: S, condition: S::Condition) -> Handle<If<S>> {
        self.plan.add_if(step, condition)
    }

    /// How a later step names the step of `handle`.
    ///
    /// # Errors
    ///
    /// As [`Plan::place`].
    pub fn place<S>(&self, handle: &Handle<S>) -> Result<StepPlace, NoPlace> {
        self.plan.place(handle)
    }

    /// What the step of `handle` answers, as a later step's subject.
    ///
    /// # Errors
    ///
    /// As [`Plan::place`].
    pub fn result<S>(&self, handle: &Handle<S>) -> Result<Subject, NoPlace> {
        self.plan.result(handle)
    }

    /// A point of what the step of `handle` answers.
    ///
    /// # Errors
    ///
    /// As [`Plan::place`].
    pub fn point<S>(&self, handle: &Handle<S>, of: PointOf) -> Result<Point, NoPlace> {
        self.plan.point(handle, of)
    }

    /// The request, its watch about `subject`.
    #[must_use]
    pub fn prepare(self, subject: Subject) -> Prepared<Answers> {
        let Self { wait, mut plan } = self;
        let watch = CaretWatch(WaitForCaret { subject, wait }).op(None);
        plan.steps.insert(0, watch);
        plan.prepare()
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
    pub fn get<S: Step>(&mut self, handle: Handle<S>) -> Result<S::Answer, StepFailed> {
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
            StepFailed::Failed(Failure::Defect)
        })
    }
}

/// Parses a request's result into its answer, or why it has none.
pub type Parse<A, F> = Box<dyn FnOnce(Results, Misread) -> Result<Result<A, F>, Malformed> + Send>;

/// What a request asks, ready to be sent, with its answer and why it may have
/// none. Its steps are private and leave it only as a [`Batch`], whose steps
/// lend no subject, so that a sealed subject it names stays in it: a feature
/// cannot take the focus's subject out of [`focus_of`] and ask it by hand.
///
/// ```compile_fail,E0451
/// use verbatim_model::peer::plan::{Prepared, focus_of};
///
/// let Prepared { steps, .. } = focus_of::<()>();
/// ```
pub struct Prepared<A, F = Unanswered> {
    pub(super) steps: Vec<Op>,
    pub(super) parse: Parse<A, F>,
}

impl<A: 'static, F: 'static> Prepared<A, F> {
    /// The batch to send, refused if it breaks a rule of the protocol, and
    /// the parse of its result.
    ///
    /// # Errors
    ///
    /// The batch's own, as [`Batch::new`] gives it.
    pub fn into_batch(self) -> (Result<Batch, Malformed>, Parse<A, F>) {
        (Batch::new(self.steps), self.parse)
    }

    /// The same request, its answer turned by `parse`, which finds why an
    /// answer the request's own parse took breaks the protocol.
    #[must_use]
    pub fn parsed<B: 'static>(
        self,
        parse: impl FnOnce(A) -> Result<B, Malformed> + Send + 'static,
    ) -> Prepared<B, F> {
        let first = self.parse;
        Prepared {
            steps: self.steps,
            parse: Box::new(move |results, misread| match first(results, misread)? {
                Ok(answer) => parse(answer).map(Ok),
                Err(failed) => Ok(Err(failed)),
            }),
        }
    }

    /// The same request, each of its walks up the ancestors sent the
    /// verdicts `standing` gives, which is asked only if it has one. Core
    /// gives them as it sends the request, so that a verdict whose half
    /// second ends while the request waits is held by no job.
    #[must_use]
    pub fn with_verdicts(mut self, standing: impl FnOnce() -> Vec<Verdict>) -> Self {
        let mut walks = self.steps.iter_mut().filter_map(|step| match step {
            Op::Ancestors(walk) => Some(walk),
            Op::Read(_)
            | Op::Test(_)
            | Op::Related(_)
            | Op::Descendants(_)
            | Op::IsOneOf(_)
            | Op::Activate(_)
            | Op::TakeFocus(_)
            | Op::Caret(_)
            | Op::ReadText(_)
            | Op::ReadRange(_)
            | Op::CompareSelection(_)
            | Op::Select(_)
            | Op::Locate(_)
            | Op::MoveBySentence(_)
            | Op::WaitForCaret(_)
            | Op::Visible(_)
            | Op::Move(_)
            | Op::FindText(_)
            | Op::ReadColours(_)
            | Op::ComparePoints(_) => None,
        });
        if let Some(first) = walks.next() {
            let verdicts = standing();
            for walk in walks {
                walk.verdicts.clone_from(&verdicts);
            }
            first.verdicts = verdicts;
        }
        self
    }

    /// The same request, its failure given as `G`.
    #[must_use]
    pub fn map_failure<G: From<F> + 'static>(self) -> Prepared<A, G> {
        let parse = self.parse;
        Prepared {
            steps: self.steps,
            parse: Box::new(move |results, misread| Ok(parse(results, misread)?.map_err(G::from))),
        }
    }
}

impl<A, F> fmt::Debug for Prepared<A, F> {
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
///     type Failure = verbatim_model::peer::Unanswered;
///
///     fn prepare(self) -> Prepared<()> {
///         self.0
///     }
/// }
/// ```
pub trait Asks: Sized + Closed {
    /// Its answer.
    type Answer: Send + 'static;

    /// Why it may have none: [`Unanswered`] for a plan, whose steps each have
    /// their own, and [`NotRead`] for a lone step.
    type Failure: From<Unanswered> + Send + 'static;

    /// The request.
    fn prepare(self) -> Prepared<Self::Answer, Self::Failure>;
}

/// A step's outcome as its answer or why it has none, which is that of the
/// step its condition tests, `tested`, when that is why it was not run.
fn outcome<S: Step>(
    outcome: StepOutcome,
    tested: Option<StepFailed>,
) -> Result<Result<S::Answer, StepFailed>, Malformed> {
    Ok(match outcome {
        StepOutcome::Done(done) => Ok(S::parse(done)?),
        StepOutcome::Refused(refusal) => Err(StepFailed::Refused(refusal)),
        StepOutcome::NotThere(_missing) => Err(StepFailed::NotThere),
        StepOutcome::Failed(why) => Err(StepFailed::Failed(why)),
        StepOutcome::Skipped => match tested {
            Some(why) => Err(why),
            None => Ok(S::skipped().ok_or(Malformed::Kind)?),
        },
    })
}

impl Closed for Plan {}

impl Asks for Plan {
    type Answer = Answers;
    type Failure = Unanswered;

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
/// as `token`, and of its ancestors up to one of `until`, at most `depth` of
/// them. It fails as the element's read does: the walk's failure is its own.
#[must_use]
pub fn of_event<S: PropertySet>(
    token: &IdRef<Token>,
    until: Vec<Known>,
    depth: u32,
) -> Prepared<Heard<S>, NotRead> {
    let subject = || Subject::Token(token.clone(), Sealed::new());
    let mut plan = Plan::new();
    let element = plan.add(Read::<S>::of(subject()).with_node());
    let line = plan.add(Ancestors::<S> {
        subject: subject(),
        until,
        depth,
        include_subject: false,
        set: PhantomData,
    });
    let Prepared { steps, parse } = plan.prepare();
    Prepared {
        steps,
        parse: Box::new(move |results, misread| {
            let got = parse(results, misread)?;
            Ok(got
                .map_err(NotRead::from)
                .and_then(|mut got| Ok(Heard::of(got.get(element)?, got.get(line)))))
        }),
    }
}

/// What the outpost read to complete a walk that the listener ended at an
/// MSAA window ([`completion`]): the program's focused object, and the chain
/// on from that window's client object. Each has its own failure.
#[derive(Debug)]
pub struct Completed<S> {
    /// The program's focused object, with its node.
    pub focus: Result<Found<S>, StepFailed>,
    /// The window's client object, then its ancestors, nearest first.
    pub line: Result<Line<S>, StepFailed>,
}

/// The completion of a UI Automation focus's walk that the listener ended at
/// the MSAA window `window` (ADR 0003, "A UI Automation focus read"): the
/// read of the program's focused object, with its node, then the walk from
/// the window's client object, which may itself be met, up to one of
/// `until`, at most `depth` of them.
#[must_use]
pub fn completion<S: PropertySet>(
    window: WindowHandle,
    until: Vec<Known>,
    depth: u32,
) -> Prepared<Completed<S>> {
    let mut plan = Plan::new();
    let focus = plan.add(Read::<S>::of(Subject::Focus(Sealed::new())).with_node());
    let line = plan.add(Ancestors::<S> {
        subject: Subject::Window {
            which: WindowOf::Handle(window),
            backend: Backend::Msaa,
            visible: false,
        },
        until,
        depth,
        include_subject: true,
        set: PhantomData,
    });
    let Prepared { steps, parse } = plan.prepare();
    Prepared {
        steps,
        parse: Box::new(move |results, misread| {
            let got = parse(results, misread)?;
            Ok(got.map(|mut got| Completed {
                focus: got.get(focus),
                line: got.get(line),
            }))
        }),
    }
}

/// What an outpost read of an MSAA focus event's object ([`of_msaa_event`]).
#[derive(Debug)]
pub struct Reached<S> {
    /// The object, after NVDA's redirect to a list's focused child.
    pub object: Found<S>,
    /// Its ancestors, or why they could not be read.
    pub line: Result<Line<S>, StepFailed>,
}

/// The read of the object an MSAA focus event names by `ids`, redirected as
/// `redirect` says (a focus's to a list's focused child, as NVDA's focus
/// handler redirects it; a foreground's and a menu start's not), with its
/// node, and of its ancestors up to one of `until`, at most `depth` of them.
/// It fails as the object's read does: the walk's failure is its own.
#[must_use]
pub fn of_msaa_event<S: PropertySet>(
    ids: MsaaIds,
    redirect: Redirect,
    until: Vec<Known>,
    depth: u32,
) -> Prepared<Reached<S>, NotRead> {
    let mut plan = Plan::new();
    let subject = Subject::Msaa { ids, redirect };
    let object = plan.add(Read::<S>::of(subject).with_node());
    // The object's read is the plan's first step.
    let line = plan.add(Ancestors::<S> {
        subject: Subject::Result(StepPlace(0)),
        until,
        depth,
        include_subject: false,
        set: PhantomData,
    });
    let Prepared { steps, parse } = plan.prepare();
    Prepared {
        steps,
        parse: Box::new(move |results, misread| {
            let got = parse(results, misread)?;
            Ok(got.map_err(NotRead::from).and_then(|mut got| {
                Ok(Reached {
                    object: got.get(object)?,
                    line: got.get(line),
                })
            }))
        }),
    }
}

/// The read of the program's focused object, with its node, which may not be
/// the one a focus event names.
#[must_use]
pub fn focus_of<S: PropertySet>() -> Prepared<Found<S>, NotRead> {
    Read::<S>::of(Subject::Focus(Sealed::new()))
        .with_node()
        .prepare()
}

/// The one step of a lone step's result.
fn lone(results: Results) -> Result<StepOutcome, Malformed> {
    let mut steps = results.steps.into_iter();
    match (steps.next(), steps.next()) {
        (Some(step), None) => Ok(step),
        (None, _) | (Some(_), Some(_)) => Err(Malformed::StepCount),
    }
}

impl<S: Step> Asks for S {
    type Answer = S::Answer;
    type Failure = NotRead;

    fn prepare(self) -> Prepared<Self::Answer, NotRead> {
        Prepared {
            steps: vec![self.op(None)],
            parse: Box::new(|results, _misread| {
                let answer = outcome::<S>(lone(results)?, None)?;
                Ok(answer.map_err(NotRead::Step))
            }),
        }
    }
}
