//! How Core writes a batch and reads its answers: a [`Plan`] of typed
//! steps, each read back through the [`Handle`] adding it gave
//! (ADR 0007, "The rewrite", "How Core asks the readers").

use std::any::Any;
use std::fmt;
use std::marker::PhantomData;
use std::sync::Arc;

use super::batch::{
    Batch, Guard, Malformed, Op, Point, PointOf, Redirect, Results, StepOutcome, StepPlace, Verdict,
};
use super::failure::{Failure, NotRead, StepFailed, Unanswered};
use super::properties::NodeApi;
use super::reference::{CoreRef, Holding, MsaaNodeRef, PlainWindow, Token, UiaNode};
use super::set::PropertySet;
use super::step::sealed::Sealed as Closed;
use super::step::{
    Ancestors, CrossingWalkAnswer, Found, GivesNodes, Heard, If, PathAnswer, PathFrom, Read, Step,
};
use super::subject::{Earlier, Subject, SubjectSeal};
use super::walk::{RawPath, Relation, StepMove, UpBy, WalkStop};
use verbatim_model::WindowHandle;
use verbatim_model::objects::MsaaIds;

/// A step's answer, of its own type, or why it has none.
type Parsed = Result<Box<dyn Any + Send>, StepFailed>;

/// Parses one step's outcome, given why the step its condition tests has no
/// answer, if it has none.
type ParseStep =
    fn(StepOutcome, usize, Option<StepFailed>, &mut Holding<'_>) -> Result<Parsed, Malformed>;

/// One step's parse, with what its answer is parsed by.
#[derive(Debug)]
struct Awaited {
    parse: ParseStep,
    /// The step's own [`places`](Step::places).
    places: usize,
    /// The step its condition tests.
    tested: Option<StepPlace>,
}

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
    parse: Vec<Awaited>,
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
    places: usize,
    tested: Option<StepFailed>,
    by: &mut Holding<'_>,
) -> Result<Parsed, Malformed> {
    let answer = outcome::<S>(step, places, tested, by)?;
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
    /// step can have.
    pub fn place<S>(&self, handle: &Handle<S>) -> Result<StepPlace, NoPlace> {
        if !Arc::ptr_eq(&self.mark, &handle.mark) {
            return Err(NoPlace::OtherPlan);
        }
        let place = u8::try_from(handle.place).map_err(|_past| NoPlace::PastLast)?;
        Ok(StepPlace(place))
    }

    /// What the step of `handle` answers, every node of it, as a later
    /// step's subject, typed by the references its answer holds.
    ///
    /// # Errors
    ///
    /// As [`place`](Self::place).
    pub fn earlier<S: GivesNodes>(&self, handle: &Handle<S>) -> Result<Earlier<S::Node>, NoPlace> {
        self.place(handle).map(|place| Earlier::new(place, None))
    }

    /// The node at `item` of the list the step of `handle` answers, as a
    /// later step's subject; a step that answers fewer has none there.
    ///
    /// # Errors
    ///
    /// As [`place`](Self::place).
    pub fn item<S: GivesNodes>(
        &self,
        handle: &Handle<S>,
        item: u32,
    ) -> Result<Earlier<S::Node>, NoPlace> {
        self.place(handle)
            .map(|place| Earlier::new(place, Some(item)))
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
        self.parse.push(Awaited {
            parse: parse_boxed::<S>,
            places: step.places(),
            tested,
        });
        self.steps.push(step.op(when));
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

/// Parses a request's result into its answer, its references held by the
/// holding given, or why it has none.
pub type Parse<A, F> =
    Box<dyn FnOnce(Results, Misread, &mut Holding<'_>) -> Result<Result<A, F>, Malformed> + Send>;

/// What a request asks, ready to be sent, with its answer and why it may have
/// none. Its steps are private and leave it only as a [`Batch`], whose steps
/// lend no subject, so that a sealed subject it names stays in it: a feature
/// cannot take the focus's subject out of [`focus_of`] and ask it by hand.
///
/// ```compile_fail,E0451
/// use verbatim_protocol::peer::plan::{Prepared, focus_of};
///
/// let Prepared { steps, .. } = focus_of::<()>();
/// ```
pub struct Prepared<A, F = Unanswered> {
    steps: Vec<Op>,
    verdicts: Vec<Verdict>,
    parse: Parse<A, F>,
}

impl<A: 'static, F: 'static> Prepared<A, F> {
    /// The batch to send, refused if it breaks a rule of the protocol, and
    /// the parse of its result.
    ///
    /// # Errors
    ///
    /// The batch's own, as [`Batch::new`] gives it.
    pub fn into_batch(self) -> (Result<Batch, Malformed>, Parse<A, F>) {
        (Batch::new(self.steps, self.verdicts), self.parse)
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
            verdicts: self.verdicts,
            parse: Box::new(
                move |results, misread, by| match first(results, misread, by)? {
                    Ok(answer) => parse(answer).map(Ok),
                    Err(failed) => Ok(Err(failed)),
                },
            ),
        }
    }

    /// The same request, sent the verdicts `standing` gives, which is asked
    /// only if one of its walks may cross into another window. Core gives
    /// them as it sends the request, so that a verdict whose half second ends
    /// while the request waits is held by no job.
    #[must_use]
    pub fn with_verdicts(mut self, standing: impl FnOnce() -> Vec<Verdict>) -> Self {
        if self.steps.iter().any(Op::crosses) {
            self.verdicts = standing();
        }
        self
    }

    /// The same request, its failure given as `G`.
    #[must_use]
    pub fn map_failure<G: From<F> + 'static>(self) -> Prepared<A, G> {
        let parse = self.parse;
        Prepared {
            steps: self.steps,
            verdicts: self.verdicts,
            parse: Box::new(move |results, misread, by| {
                Ok(parse(results, misread, by)?.map_err(G::from))
            }),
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
/// use verbatim_protocol::peer::Asks;
/// use verbatim_protocol::peer::plan::Prepared;
///
/// struct Mine(Prepared<()>);
///
/// impl Asks for Mine {
///     type Answer = ();
///     type Failure = crate::peer::Unanswered;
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
    places: usize,
    tested: Option<StepFailed>,
    by: &mut Holding<'_>,
) -> Result<Result<S::Answer, StepFailed>, Malformed> {
    Ok(match outcome {
        StepOutcome::Done(done) => Ok(S::parse(done, places, by)?),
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
            verdicts: Vec::new(),
            parse: Box::new(move |results, misread, by| {
                if results.steps.len() != parse.len() {
                    return Err(Malformed::StepCount);
                }
                let mut steps: Vec<Option<Parsed>> = Vec::with_capacity(parse.len());
                for (step, awaited) in results.steps.into_iter().zip(parse) {
                    let Awaited {
                        parse,
                        places,
                        tested,
                    } = awaited;
                    let tested = tested.and_then(|on| steps.get(usize::from(on.0))?.as_ref());
                    let tested = tested.and_then(|tested| tested.as_ref().err().copied());
                    steps.push(Some(parse(step, places, tested, by)?));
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

/// The read of an event's element, of set `S`, which the reader that told
/// the event keeps as `token`, with its API in place of its node, as
/// [`Heard`] has, and of its parent, of set `P`: `None` when it has none or
/// its read failed, which never fails the element's.
#[must_use]
pub fn of_token<S: PropertySet, P: PropertySet>(
    token: &CoreRef<Token>,
) -> Prepared<(Found<S, NodeApi>, Option<P>), NotRead> {
    let subject = || Subject::<CoreRef<UiaNode>>::token(token, SubjectSeal::new()).into();
    let mut plan = Plan::new();
    let element = plan.add(Read::<S>::of(subject()).with_node());
    let parent = plan.add(PathFrom::<P> {
        start: subject(),
        path: RawPath::of([Relation::Move(StepMove::Parent)]),
        set: PhantomData,
    });
    let Prepared {
        steps,
        verdicts,
        parse,
    } = plan.prepare();
    Prepared {
        steps,
        verdicts,
        parse: Box::new(move |results, misread, by| {
            let got = parse(results, misread, by)?;
            Ok(
                got.map_err(NotRead::from).and_then(|mut got| {
                    let element = got.get(element)?.without_node();
                    let parent = match got.get(parent) {
                        Ok(PathAnswer::Node(parent)) => Some(parent.read),
                        // The reader logged a read that failed.
                        Ok(PathAnswer::Missed { .. })
                        | Err(
                            StepFailed::NotThere | StepFailed::Failed(_) | StepFailed::Refused(_),
                        ) => None,
                    };
                    Ok((element, parent))
                }),
            )
        }),
    }
}

/// The read of an event's element, as [`of_token`], and of its ancestors, of
/// set `A`, ended as `stop` says. It fails as the element's read does: the
/// walk's failure is its own.
#[must_use]
pub fn of_event<S: PropertySet, A: PropertySet>(
    token: &CoreRef<Token>,
    stop: WalkStop,
) -> Prepared<Heard<S, A>, NotRead> {
    let subject = || Subject::<CoreRef<UiaNode>>::token(token, SubjectSeal::new()).into();
    let mut plan = Plan::new();
    let element = plan.add(Read::<S>::of(subject()).with_node());
    let walked = plan.add(Ancestors::<A> {
        start: subject(),
        up: UpBy::Container,
        include_start: false,
        stop,
        set: PhantomData,
    });
    let Prepared {
        steps,
        verdicts,
        parse,
    } = plan.prepare();
    Prepared {
        steps,
        verdicts,
        parse: Box::new(move |results, misread, by| {
            let got = parse(results, misread, by)?;
            Ok(got
                .map_err(NotRead::from)
                .and_then(|mut got| Ok(Heard::of(got.get(element)?, got.get(walked)))))
        }),
    }
}

/// What the outpost read to complete a walk that the listener ended at an
/// MSAA window ([`completion`]): the program's focused object, and the chain
/// on from that window's client object. Each has its own failure.
#[derive(Debug)]
pub struct Completed<S, A> {
    /// The program's focused object, with its node.
    pub focus: Result<Found<S>, StepFailed>,
    /// The window's client object, then its ancestors, nearest first.
    pub ancestors: Result<CrossingWalkAnswer<A>, StepFailed>,
}

/// The completion of a UI Automation focus's walk that the listener ended at
/// the MSAA window `window` (ADR 0003, "A UI Automation focus read"): the
/// read of the program's focused object, of set `S`, with its node, then the
/// walk from the window's client object, of set `A`, which may itself be
/// met, ended as `stop` says.
#[must_use]
pub fn completion<S: PropertySet, A: PropertySet>(
    window: WindowHandle,
    stop: WalkStop,
) -> Prepared<Completed<S, A>> {
    let mut plan = Plan::new();
    let focus =
        plan.add(Read::<S>::of(Subject::<CoreRef<UiaNode>>::focus(SubjectSeal::new())).with_node());
    let walked = plan.add(Ancestors::<A> {
        start: Subject::<MsaaNodeRef>::window(window).into(),
        up: UpBy::Container,
        include_start: true,
        stop,
        set: PhantomData,
    });
    let Prepared {
        steps,
        verdicts,
        parse,
    } = plan.prepare();
    Prepared {
        steps,
        verdicts,
        parse: Box::new(move |results, misread, by| {
            let got = parse(results, misread, by)?;
            Ok(got.map(|mut got| Completed {
                focus: got.get(focus),
                ancestors: got.get(walked),
            }))
        }),
    }
}

/// The read of the object an MSAA focus event names by `ids`, redirected as
/// `redirect` says (a focus's to a list's focused child, as NVDA's focus
/// handler redirects it; a foreground's and a menu start's not), with its node
/// and no walk: what the candidate's judgements read before it is queued, its
/// ancestors read at its job's turn, as NVDA's `doPreGainFocus` reads them.
#[must_use]
pub fn of_msaa_event<S: PropertySet>(
    ids: MsaaIds,
    redirect: Redirect,
) -> Prepared<Found<S>, NotRead> {
    Read::<S>::of(Subject::<MsaaNodeRef>::event(ids, redirect))
        .with_node()
        .prepare()
}

/// The read of `window` as NVDA's plain `Window`, with its node and no walk, by
/// the focus listener's plain slot.
#[must_use]
pub fn of_plain<S: PropertySet>(window: WindowHandle) -> Prepared<Found<S>, NotRead> {
    Read::<S>::of(Subject::<CoreRef<PlainWindow>>::plain(window))
        .with_node()
        .prepare()
}

/// The read of the program's focused object, with its node, which may not be
/// the one a focus event names.
#[must_use]
pub fn focus_of<S: PropertySet>() -> Prepared<Found<S>, NotRead> {
    Read::<S>::of(Subject::<CoreRef<UiaNode>>::focus(SubjectSeal::new()))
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
        let places = self.places();
        Prepared {
            steps: vec![self.op(None)],
            verdicts: Vec::new(),
            parse: Box::new(move |results, _misread, by| {
                let answer = outcome::<S>(lone(results)?, places, None, by)?;
                Ok(answer.map_err(NotRead::Step))
            }),
        }
    }
}
