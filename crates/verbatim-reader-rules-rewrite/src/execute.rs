//! The step executor: runs a batch's steps through a [`Platform`], one
//! segment after another. The steps over a text are in `execute/text.rs`.

#[cfg(test)]
mod calls_tests;
#[cfg(test)]
mod programs_tests;
#[cfg(test)]
mod reads_tests;
#[cfg(test)]
mod steps_tests;
mod text;

pub use self::text::{CaretRead, MoveRead, Raw, TextRead, VisibleRead};
pub use crate::text::{Unit, char_count, range_text, reads_ahead, text_range_unit};

use std::collections::BTreeSet;
use std::sync::Arc;
use verbatim_model::objects::{MsaaIds, RuntimeId};
use verbatim_windows_calls::api::uia::TreeStep;
use verbatim_windows_calls::api::uia::UiaPropertyId;

use verbatim_model::DEFECT_TARGET;
use verbatim_model::WindowHandle;
use verbatim_model::matcher::Matcher;
use verbatim_model::property::PropertyId;
use verbatim_protocol::peer::AppFailure;
use verbatim_protocol::peer::NodeWindow;
use verbatim_protocol::peer::batch::Point;
use verbatim_protocol::peer::batch::{
    Ancestry, Batch, Descendant, Descended, Done, Holds, Missing, NodeRead, Op, Order, StepOutcome,
    StepPlace, StepRefusal, Subject, Tested, Verdict, View, Walk, WalkEnd, When, Windows,
};
use verbatim_protocol::peer::{Failure, Follow, Id, IdRef, NamesIds, PropertyReads};

use crate::arena::{Arena, Held, HeldObject, Names, Node, NotHeld, WindowNode};
use crate::event::named_programs;
use crate::node::{AnswerPrograms, Crossing, Finder, PlainNow, Reached};
use crate::platform::Apis;
use crate::platform::{
    self, Abandoned, CallError, PlainFacts, PlainRead, Platform, UnopenedElement, Windows as _,
};
use crate::run::{FollowedElement, Found, Opened, Owners, Run};

use crate::text::Miss;
use crate::values::{self, Object, Source, WindowSet, cache_for};

/// What a follow of `follow` finds to register on: its node, and the
/// object followed with it, each that is a UI Automation element, with its
/// nearest window. The listener hears the events of an MSAA object, and of
/// a window's, which is not fetched.
///
/// # Errors
///
/// What it names is gone, or a check of it failed.
pub fn open<P: Apis>(
    platform: &mut Platform<P>,
    arena: &Arena<P>,
    names: &Names<P::Element>,
    follow: &Follow,
) -> Result<Opened<P::Element>, Unanswered> {
    let mut reads = AnswerPrograms::default();
    let mut elements = Vec::new();
    for followed in [Some(&follow.node), follow.extra.as_ref()]
        .into_iter()
        .flatten()
    {
        let mut finder = Finder {
            platform: &mut *platform,
            reads: &mut reads,
            arena,
            names,
        };
        let held = finder.arena.object(followed.id(), names);
        if let Reached::Node(node) = reach(&mut finder, held)?
            && let (Object::Uia(element), window) = node.into_object()
        {
            elements.push((element, window.handle));
        }
    }
    // Put on their way only once all are found, so that a failure drops
    // none unopened.
    let elements = elements
        .into_iter()
        .map(|(element, window)| FollowedElement {
            element: UnopenedElement::of::<P>(element),
            window,
        });
    Ok(Opened {
        elements: elements.collect(),
        group: follow.group,
    })
}

/// What a kept object `held` names now, checked to still be there; a
/// window's own object is not fetched. A check that found it gone names
/// nothing now; one that failed or was refused learnt nothing, so the step
/// fails.
fn reach<P: Apis>(
    finder: &mut Finder<'_, P>,
    held: Result<HeldObject<P>, NotHeld>,
) -> Answered<Reached<P>> {
    let kept = |error| match error {
        CallError::Gone => GONE,
        error @ (CallError::Failed(_) | CallError::Refused | CallError::Defect) => {
            Unanswered::from(error)
        }
    };
    Ok(match held.map_err(missed)? {
        HeldObject::Node(node) => {
            finder.still(&node).map_err(kept)?;
            Reached::Node(node)
        }
        HeldObject::Window(window) => {
            finder
                .still_at(&window.window, &window.class)
                .map_err(kept)?;
            Reached::Window(window)
        }
        HeldObject::Plain(window) => Reached::Plain(window, PlainNow::Held),
    })
}

/// Whether this step begins a job of its own, so that a `Cancel` read
/// before it is in time: it acts on the application.
const fn acts(op: &Op) -> bool {
    matches!(
        op,
        Op::Activate(_) | Op::TakeFocus(_) | Op::Select(_) | Op::MoveBySentence(_)
    )
}

/// Steps one after another that one job runs, which a platform may answer
/// in one call.
#[derive(Debug)]
pub struct Segment<'a, P: Apis> {
    pub(crate) run: &'a mut Run,
    pub(crate) arena: &'a mut Arena<P>,
    /// What its batch is lent.
    pub(crate) names: &'a Names<P::Element>,
}

/// A node a run names outside the steps a remote program runs, found by
/// calls ([`Segment::import`]).
#[derive(Debug)]
pub struct Imported<P: Apis>(Node<P>);

impl<P: Apis> Imported<P> {
    /// Its object.
    #[must_use]
    pub const fn object(&self) -> &Object<P> {
        self.0.object()
    }

    /// Its nearest window.
    #[must_use]
    pub const fn window(&self) -> &NodeWindow {
        &self.0.window
    }
}

/// Why a run's subject or point was not found for a remote program
/// ([`Segment::import`]): why its step would have no answer.
#[derive(Clone, Copy, Debug)]
pub struct Unfound(Unanswered);

impl Unfound {
    /// Why the step would have no answer.
    #[must_use]
    pub const fn why(self) -> Unanswered {
        self.0
    }
}

/// What a remote program read of a run of a segment's steps, parsed once
/// against those steps: one read for each step from the segment's next
/// on, in order, each of its own step's kind, and none past the last step
/// the program took ([`ProgramReads::parse`]). It may answer fewer steps
/// than the program took, when the program stopped early; the rest run by
/// calls.
#[derive(Debug)]
pub(crate) struct ProgramReads<R> {
    reads: Vec<Raw<R>>,
}

/// Why a program's reads do not parse against its steps: a defect of the
/// program's plan, for which no read is taken and the segment's steps run
/// by calls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Misread {
    /// The program's first step is not the segment's next.
    NotNext {
        /// The program's first step.
        first: usize,
        /// The segment's next.
        next: usize,
    },
    /// Its last step is before its first, or past the batch's end.
    NoSuchSteps {
        /// The first.
        first: usize,
        /// The last.
        last: usize,
    },
    /// More reads than steps from the first through the last.
    PastLast {
        /// How many reads.
        reads: usize,
        /// How many steps.
        steps: usize,
    },
    /// Fewer reads than steps, though the program did not stop early.
    Short {
        /// How many reads.
        reads: usize,
        /// How many steps.
        steps: usize,
    },
    /// The read at this place is not of its step's kind.
    OtherKind(usize),
}

impl<R> ProgramReads<R> {
    /// Parses `reads`, read for the steps `first` through `last` of
    /// `steps`, the segment's next being `next`; `stopped` says whether the
    /// program stopped before its last step.
    ///
    /// # Errors
    ///
    /// The first [`Misread`] found; then nothing is taken.
    pub(crate) fn parse(
        steps: &[Op],
        next: usize,
        (first, last): (usize, usize),
        reads: Vec<Raw<R>>,
        stopped: bool,
    ) -> Result<Self, Misread> {
        if first != next {
            return Err(Misread::NotNext { first, next });
        }
        let taken = (first <= last)
            .then(|| steps.get(first..=last))
            .flatten()
            .ok_or(Misread::NoSuchSteps { first, last })?;
        let (count, read) = (taken.len(), reads.len());
        if read > count {
            return Err(Misread::PastLast {
                reads: read,
                steps: count,
            });
        }
        if read < count && !stopped {
            return Err(Misread::Short {
                reads: read,
                steps: count,
            });
        }
        let places = (first..).zip(taken.iter().zip(&reads));
        if let Some((place, _)) = places.into_iter().find(|(_, (step, raw))| !raw.reads(step)) {
            return Err(Misread::OtherKind(place));
        }
        Ok(Self { reads })
    }
}

impl<R> Raw<R> {
    /// Whether it is what `op`'s step reads.
    fn reads(&self, op: &Op) -> bool {
        matches!(
            (op, self),
            (Op::Caret(_), Self::Caret(_))
                | (Op::ReadText(_), Self::ReadText(_))
                | (Op::ReadRange(_), Self::ReadRange { .. })
                | (Op::Select(_), Self::Select(_))
                | (Op::Visible(_), Self::Visible(_))
                | (Op::Move(_), Self::Move(_))
                | (Op::ComparePoints(_), Self::ComparePoints(_))
        )
    }
}

/// Why a step, or a follow's opening, has no answer.
#[derive(serde::Serialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unanswered {
    /// It was refused, for this reason.
    Refused(StepRefusal),
    /// What it names is not there.
    NotThere(Missing),
    /// It failed, so.
    Failed(Failure),
    /// Its condition does not hold, or tests a step that has no answer.
    Skipped,
    /// A call was refused, since its worker was abandoned: the run stops,
    /// and no step answers it, since no message carries it
    /// (`books/dev/src/reference/crates/verbatim-reader-rules-rewrite.md`, "The platform").
    Abandoned,
}

impl Unanswered {
    /// The step's outcome.
    ///
    /// # Errors
    ///
    /// [`Abandoned`] for a refused call, which no outcome carries.
    pub const fn outcome(self) -> Result<StepOutcome, Abandoned> {
        Ok(match self {
            Self::Refused(refusal) => StepOutcome::Refused(refusal),
            Self::NotThere(missing) => StepOutcome::NotThere(missing),
            Self::Failed(why) => StepOutcome::Failed(why),
            Self::Skipped => StepOutcome::Skipped,
            Self::Abandoned => return Err(Abandoned),
        })
    }
}

impl From<CallError> for Unanswered {
    fn from(error: CallError) -> Self {
        match error {
            CallError::Gone => Self::NotThere(Missing::Object),
            CallError::Failed(why) => Self::Failed(Failure::Call(why)),
            CallError::Refused => Self::Abandoned,
            CallError::Defect => Self::Failed(Failure::Defect),
        }
    }
}

impl From<Miss> for Unanswered {
    fn from(miss: Miss) -> Self {
        match miss {
            Miss::NoSuchUnit => Self::Refused(StepRefusal::NoSuchUnit),
            Miss::NoText => Self::Refused(StepRefusal::NoText),
            Miss::Call(error) => error.into(),
        }
    }
}

type Answered<T> = Result<T, Unanswered>;

/// Of a reference to an object no longer there, of the wrong sort, or of
/// another reader.
const GONE: Unanswered = Unanswered::NotThere(Missing::Id);

impl From<crate::run::Unreached> for Unanswered {
    fn from(_: crate::run::Unreached) -> Self {
        Self::Failed(Failure::Defect)
    }
}

/// What a step that named a held id answers when the id names nothing of
/// the kind it asked: gone once released, and a defect, logged where it
/// was found, when it names another kind.
const fn missed(miss: NotHeld) -> Unanswered {
    match miss {
        NotHeld::Released => GONE,
        NotHeld::WrongKind => Unanswered::Failed(Failure::Defect),
    }
}

const UNSUPPORTED: Unanswered = Unanswered::Refused(StepRefusal::Unsupported);

impl<P: Apis> Segment<'_, P> {
    /// The steps it runs.
    pub fn steps(&self) -> impl Iterator<Item = &Op> {
        let steps = self.run.batch.steps().iter().skip(self.run.place());
        steps.enumerate().map_while(|(place, step)| {
            let begins = place > 0 && acts(step);
            (!begins).then_some(step)
        })
    }

    /// The place in its batch of the next step to answer.
    #[must_use]
    pub fn place(&self) -> usize {
        self.run.place()
    }

    /// Its batch, whose steps from [`Self::place`] on are [`Self::steps`].
    #[must_use]
    pub fn batch(&self) -> Arc<Batch> {
        Arc::clone(&self.run.batch)
    }

    /// Whether an act may still run: its request's due has not passed.
    /// The calls fail an act once it has, and every step after it.
    pub fn may_act(&self, platform: &mut Platform<P>) -> bool {
        !matches!(self.run.deadline, Some(due) if platform.now() > due)
    }

    /// Answers them by ordinary calls.
    ///
    /// # Errors
    ///
    /// [`Abandoned`] when a call was refused, since its worker was
    /// abandoned: the run stops at that step.
    pub fn by_calls(mut self, platform: &mut Platform<P>) -> Result<(), Abandoned> {
        let count = self.steps().count();
        self.calls(platform, count)
    }

    /// Answers by ordinary calls its steps up to and through the one at
    /// `through`, a place in its batch; none when the next is past it.
    ///
    /// # Errors
    ///
    /// [`Abandoned`] when a call was refused: the run stops at that step.
    pub fn run_calls(
        &mut self,
        platform: &mut Platform<P>,
        through: usize,
    ) -> Result<(), Abandoned> {
        let to_go = through.saturating_add(1).saturating_sub(self.run.place());
        let count = self.steps().count().min(to_go);
        self.calls(platform, count)
    }

    /// Answers its next `count` steps by calls. A step that acts once its
    /// request's due has passed fails it and every step after it; a
    /// refused call stops the run.
    fn calls(&mut self, platform: &mut Platform<P>, count: usize) -> Result<(), Abandoned> {
        let batch = Arc::clone(&self.run.batch);
        let steps = batch.steps().iter().skip(self.run.place());
        for step in steps.take(count) {
            if acts(step) && !self.may_act(platform) {
                tracing::debug!(
                    step = self.run.place(),
                    "an act past its due; it and every step after it fail"
                );
                self.run.fail_rest(Failure::PastDue);
                return Ok(());
            }
            let mut found = Found::default();
            let outcome = match self.step(platform, step, &mut found) {
                Ok(done) => StepOutcome::Done(done),
                Err(unanswered) => unanswered.outcome()?,
            };
            self.answer(outcome, found);
        }
        Ok(())
    }

    /// Gives the next step its outcome, gathering the programs of the
    /// windows it names for a run that tells them. It takes the step's
    /// failure, so logs it: a defect was logged where it was found.
    fn answer(&mut self, mut outcome: StepOutcome, found: Found) {
        if let StepOutcome::Failed(why) = &outcome
            && *why != Failure::Defect
        {
            tracing::debug!(?why, step = self.run.place(), "a step failed");
        }
        if let Owners::Read(programs) = &mut self.run.owners {
            outcome.names_ids(&mut |named| {
                if let Some(window) = named.window() {
                    named_programs(programs, &window);
                }
            });
        }
        self.run.answer_with(outcome, found);
    }

    /// The object a step's subject names, found by calls, for a remote
    /// program that reads it: what the run names outside itself.
    ///
    /// # Errors
    ///
    /// [`Unfound`] when the subject cannot be found.
    pub fn import(
        &mut self,
        platform: &mut Platform<P>,
        subject: &Subject,
    ) -> Result<Imported<P>, Unfound> {
        self.one(platform, subject).map(Imported).map_err(Unfound)
    }

    /// A point in an imported node's text, found by calls, for a remote
    /// program that starts from it.
    ///
    /// # Errors
    ///
    /// [`Unfound`] when the point cannot be found.
    pub fn import_point(
        &mut self,
        platform: &mut Platform<P>,
        of: &Imported<P>,
        point: &Point,
    ) -> Result<P::Range, Unfound> {
        self.point(platform, &of.0, point).map_err(Unfound)
    }

    /// Answers the segment's next steps from what a remote program read of
    /// the text of `of` for its steps `first` through `last`, parsed once
    /// against them ([`ProgramReads::parse`]), each by the assembly its
    /// calls' read takes ([`Raw`]); `stopped` says whether the program
    /// stopped before its last step.
    ///
    /// # Errors
    ///
    /// The [`Misread`] that makes the reads no answer of these steps; then
    /// no step is answered.
    pub fn take_program_reads(
        &mut self,
        of: &Imported<P>,
        (first, last): (usize, usize),
        reads: Vec<Raw<P::Range>>,
        stopped: bool,
    ) -> Result<(), Misread> {
        let batch = Arc::clone(&self.run.batch);
        let next = self.run.place();
        let reads = ProgramReads::parse(batch.steps(), next, (first, last), reads, stopped)?;
        let steps = batch.steps().iter().skip(first);
        for (step, raw) in steps.zip(reads.reads) {
            let mut found = Found::default();
            let outcome = match self.assemble(step, of.0.window.clone(), raw, &mut found) {
                Ok(done) => StepOutcome::Done(done),
                Err(unassembled) => unassembled.outcome(),
            };
            self.answer(outcome, found);
        }
        Ok(())
    }

    /// Reads by calls what the next step, a text step, reads, answering
    /// nothing: for the remote-program contract suite, which compares it
    /// with a program's read of the same step and then answers it with
    /// [`Self::take_program_reads`].
    ///
    /// # Errors
    ///
    /// [`Unfound`] when the step cannot be read: its outcome by calls.
    pub fn read_by_calls(&mut self, platform: &mut Platform<P>) -> Result<Raw<P::Range>, Unfound> {
        let batch = Arc::clone(&self.run.batch);
        let step = batch.steps().get(self.run.place());
        let step = step.ok_or(Unfound(Unanswered::Skipped))?;
        self.gather(platform, step)
            .map(|(_, raw)| raw)
            .map_err(Unfound)
    }

    /// What a walk of this run is lent, with Core's standing `verdicts`.
    fn crossing<'v>(&self, verdicts: &'v [Verdict]) -> Crossing<'v> {
        Crossing {
            verdicts,
            stops_at_msaa: self.run.stops_at_msaa(),
            probes: Vec::new(),
        }
    }

    fn finder<'b>(&'b mut self, platform: &'b mut Platform<P>) -> Finder<'b, P> {
        Finder {
            platform,
            reads: &mut self.run.reads,
            arena: self.arena,
            names: self.names,
        }
    }

    /// Whether a step's condition lets it run.
    fn runs(&mut self, platform: &mut Platform<P>, op: &Op) -> Answered<bool> {
        let (holds, negated) = match op.when() {
            When::Always => return Ok(true),
            When::Step(when) => (self.run.holds(when.test.on)?, when.negated),
            When::Text(when) => match &when.test {
                Holds::Step(test) => (self.run.holds(test.on)?, when.negated),
                Holds::NotAfter { point, than } => {
                    // Only a text step takes this test, and each names its text.
                    let Some(subject) = op.subject() else {
                        return Err(UNSUPPORTED);
                    };
                    let node = self.one(platform, subject)?;
                    let order = self.order(platform, &node, (point, than))?;
                    (Some(order != Order::After), when.negated)
                }
            },
        };
        Ok(crate::run::lets_run(holds, negated))
    }

    /// Gives `subject` the keyboard focus, by its own API's call.
    fn take_focus(&mut self, platform: &mut Platform<P>, subject: &Subject) -> Answered<()> {
        let node = self.one(platform, subject)?;
        match node.object() {
            Object::Uia(element) => platform.set_focus(element)?,
            Object::Msaa(object) => platform.take_focus(object)?,
        }
        Ok(())
    }

    fn step(&mut self, platform: &mut Platform<P>, op: &Op, found: &mut Found) -> Answered<Done> {
        if !self.runs(platform, op)? {
            return Err(Unanswered::Skipped);
        }
        Ok(match op {
            Op::Read(step) => {
                let subject = self.one_reached(platform, &step.subject)?;
                Done::Read(self.read(platform, subject, &step.set, found)?)
            }
            Op::Test(step) => {
                let subject = self.one_reached(platform, &step.subject)?;
                let set = step.matcher.properties();
                let node = self.read(platform, subject, &set, found)?;
                let matched = matches(&step.matcher, &node.values)?;
                found.holds = matched;
                Done::Test(Tested { matched, node })
            }
            Op::Related(step) => {
                // A plain window has none it reads, the approved difference of
                // `docs/parity/focus-events.md`, "Reads of the focus NVDA
                // makes itself".
                let node = match self.one_reached(platform, &step.subject)? {
                    Reached::Plain(..) => return Ok(Done::Related(Vec::new())),
                    reached @ (Reached::Node(_) | Reached::Window(_)) => {
                        self.fetch(platform, reached)?
                    }
                };
                let cache = cache_for(&step.set);
                // A parent it reads takes no verdict, and keeps no probe.
                let mut crossing = self.crossing(&[]);
                let nodes =
                    self.finder(platform)
                        .related(&node, step.relation, &mut crossing, &cache)?;
                Done::Related(self.read_all(platform, nodes, &step.set, found)?)
            }
            Op::Ancestors(step) => self.ancestors(platform, step, found)?,
            Op::Descendants(step) => {
                let reached = self.reached(platform, &step.subject)?;
                let objects = reached.into_iter().filter(|reached| match reached {
                    // A plain window has none it reads, as for `Related`.
                    Reached::Plain(..) => false,
                    Reached::Node(_) | Reached::Window(_) => true,
                });
                let objects: Vec<_> = objects.collect();
                let starts = objects
                    .into_iter()
                    .map(|reached| self.fetch(platform, reached))
                    .collect::<Answered<Vec<_>>>()?;
                let crossing = match &step.walk.windows {
                    Windows::Cross { verdicts } => Some(self.crossing(verdicts)),
                    Windows::Raw => None,
                };
                let mut down = Down {
                    walk: &step.walk,
                    set: &step.set,
                    visited: 0,
                    seen: BTreeSet::new(),
                    repeated: false,
                    complete: true,
                    nodes: Vec::new(),
                    crossing,
                };
                for (root, start) in (0..).zip(starts) {
                    let at = At {
                        root,
                        parent: None,
                        depth: 0,
                    };
                    self.descend(platform, &mut down, start, at, found)?;
                }
                // A raw walk crosses into no window, so makes no probe.
                let probes = match down.crossing {
                    Some(crossing) => crossing.probes,
                    None => Vec::new(),
                };
                Done::Descendants(Descended {
                    nodes: down.nodes,
                    complete: down.complete,
                    probes,
                })
            }
            Op::IsOneOf(step) => {
                let which = match self.one_reached(platform, &step.subject)? {
                    Reached::Plain(window, _) => self.plain_one_of(window.handle, step)?,
                    reached @ (Reached::Node(_) | Reached::Window(_)) => {
                        let node = self.fetch(platform, reached)?;
                        self.is_one_of(platform, &node, step)?
                    }
                };
                found.holds = which.is_some();
                Done::IsOneOf(which)
            }
            Op::TakeFocus(step) => Done::TakeFocus(self.take_focus(platform, &step.subject)?),
            op @ (Op::Activate(_)
            | Op::Caret(_)
            | Op::ReadText(_)
            | Op::ReadRange(_)
            | Op::CompareSelection(_)
            | Op::Select(_)
            | Op::Locate(_)
            | Op::MoveBySentence(_)
            | Op::Visible(_)
            | Op::Move(_)
            | Op::FindText(_)
            | Op::ReadColours(_)
            | Op::ComparePoints(_)) => return self.text_step(platform, op, found),
        })
    }

    /// Which of the nodes Core names the subject is.
    fn is_one_of(
        &mut self,
        platform: &mut Platform<P>,
        node: &Node<P>,
        step: &verbatim_protocol::peer::batch::IsOneOf,
    ) -> Answered<Option<u32>> {
        for (place, (name, at_address)) in (0..).zip(step.candidates.iter()) {
            // A node no longer kept, or a window's object gone, is none the
            // subject is; a fetch not made fails the step, which compared
            // nothing.
            let known = match self.arena.object(name.id(), self.names) {
                Ok(HeldObject::Node(known)) => known,
                Ok(HeldObject::Window(known)) => match self.finder(platform).client(&known) {
                    Ok(known) => known,
                    Err(CallError::Gone) => continue,
                    Err(error) => return Err(error.into()),
                },
                Ok(HeldObject::Plain(_)) | Err(NotHeld::Released) => continue,
                Err(miss @ NotHeld::WrongKind) => return Err(missed(miss)),
            };
            let mut finder = self.finder(platform);
            let is = if at_address {
                finder.at_address(node, &known)?
            } else {
                finder.same(node, &known)?
            };
            if is {
                return Ok(Some(place));
            }
        }
        Ok(None)
    }

    /// A plain window's place among the nodes Core names: its own, none
    /// otherwise, since nothing else is the same object.
    fn plain_one_of(
        &self,
        window: WindowHandle,
        step: &verbatim_protocol::peer::batch::IsOneOf,
    ) -> Answered<Option<u32>> {
        for (place, (name, _)) in (0..).zip(step.candidates.iter()) {
            match self.arena.object(name.id(), self.names) {
                Ok(HeldObject::Plain(known)) if known.handle == window => return Ok(Some(place)),
                Ok(HeldObject::Plain(_) | HeldObject::Node(_) | HeldObject::Window(_))
                | Err(NotHeld::Released) => {}
                Err(miss @ NotHeld::WrongKind) => return Err(missed(miss)),
            }
        }
        Ok(None)
    }

    /// Keeps an object for its batch.
    fn keep(&mut self, held: Held<P>) -> Id {
        let id = self.arena.keep(held);
        self.run.kept.push(id);
        id
    }

    /// The node an earlier step found.
    fn kept(&self, id: Id) -> Answered<Reached<P>> {
        match self.arena.object(id, self.names) {
            Ok(HeldObject::Node(node)) => Ok(Reached::Node(node)),
            Ok(HeldObject::Window(window)) => Ok(Reached::Window(window)),
            Ok(HeldObject::Plain(window)) => Ok(Reached::Plain(window, PlainNow::Held)),
            Err(NotHeld::Released) => Err(Unanswered::NotThere(Missing::Object)),
            Err(miss @ NotHeld::WrongKind) => Err(missed(miss)),
        }
    }

    fn one(&mut self, platform: &mut Platform<P>, subject: &Subject) -> Answered<Node<P>> {
        let first = self.subjects(platform, subject)?.into_iter().next();
        first.ok_or(Unanswered::NotThere(Missing::Object))
    }

    /// What a subject names first, a window's object not fetched.
    fn one_reached(
        &mut self,
        platform: &mut Platform<P>,
        subject: &Subject,
    ) -> Answered<Reached<P>> {
        let first = self.reached(platform, subject)?.into_iter().next();
        first.ok_or(Unanswered::NotThere(Missing::Object))
    }

    /// The objects a subject names, a window's own fetched.
    fn subjects(
        &mut self,
        platform: &mut Platform<P>,
        subject: &Subject,
    ) -> Answered<Vec<Node<P>>> {
        let reached = self.reached(platform, subject)?;
        reached
            .into_iter()
            .map(|reached| self.fetch(platform, reached))
            .collect()
    }

    /// A node, a window's own object fetched: the one fetch of it, whose
    /// failure is the call's. A plain window has no object, so a step that
    /// needs one is refused, as NVDA's `doAction` raises on a plain window
    /// (`NVDAObjects/__init__.py` 612 to 616).
    fn fetch(&mut self, platform: &mut Platform<P>, reached: Reached<P>) -> Answered<Node<P>> {
        match reached {
            Reached::Node(node) => Ok(node),
            Reached::Window(window) => Ok(self.finder(platform).client(&window)?),
            Reached::Plain(..) => Err(UNSUPPORTED),
        }
    }

    /// What a subject names, a window's own object not fetched.
    fn reached(
        &mut self,
        platform: &mut Platform<P>,
        subject: &Subject,
    ) -> Answered<Vec<Reached<P>>> {
        let found = match subject {
            Subject::Node(name) => return Ok(vec![self.by_id(platform, name)?]),
            Subject::Token(name, _) => return Ok(vec![self.by_id(platform, name)?]),
            Subject::Result(of) => {
                let nodes = self.earlier(*of)?.nodes.iter();
                return nodes.map(|id| self.kept(*id)).collect();
            }
            Subject::Item { of, index } => {
                let nodes = &self.earlier(*of)?.nodes;
                let id = usize::try_from(*index)
                    .ok()
                    .and_then(|index| nodes.get(index));
                let id = *id.ok_or(Unanswered::NotThere(Missing::Object))?;
                return Ok(vec![self.kept(id)?]);
            }
            Subject::Msaa { ids, redirect } => self
                .finder(platform)
                .msaa(*ids, *redirect)
                .map(Reached::Node),
            Subject::Window {
                window,
                backend,
                visible,
            } => self.finder(platform).window(*window, *backend, *visible),
            Subject::Focus(_) => self.finder(platform).focus().map(Reached::Node),
            Subject::Plain(window) => self
                .finder(platform)
                .plain(*window)
                .map(|(window, now)| Reached::Plain(window, now)),
        };
        Ok(vec![found?])
    }

    /// What a kept id names now, checked to still be there; a window's own
    /// object is not fetched. A check that found it gone names nothing now;
    /// one that failed or was refused learnt nothing, so the step fails.
    fn by_id<K>(&mut self, platform: &mut Platform<P>, name: &IdRef<K>) -> Answered<Reached<P>> {
        let held = self.arena.object(name.id(), self.names);
        reach(&mut self.finder(platform), held)
    }

    /// The node a kept id names, a window's own object fetched.
    pub(crate) fn node_by_id<K>(
        &mut self,
        platform: &mut Platform<P>,
        name: &IdRef<K>,
    ) -> Answered<Node<P>> {
        let reached = self.by_id(platform, name)?;
        self.fetch(platform, reached)
    }

    /// What an earlier step found.
    fn earlier(&self, of: StepPlace) -> Answered<&Found> {
        self.run
            .found(of)?
            .ok_or(Unanswered::NotThere(Missing::Object))
    }

    /// Reads an object for the answer, an element's properties together. A
    /// window's own object is fetched only when a property in `set` needs
    /// it, not for the window's facts alone, nor for an empty set.
    fn read(
        &mut self,
        platform: &mut Platform<P>,
        reached: Reached<P>,
        set: &[PropertyId],
        found: &mut Found,
    ) -> Answered<NodeRead> {
        let mut node = match reached {
            Reached::Plain(window, now) => {
                let facts = match now {
                    PlainNow::Read(facts) => facts,
                    PlainNow::Held => match platform.plain(window.handle) {
                        PlainRead::Found(facts) => facts,
                        // NVDA's answer for a dead handle.
                        PlainRead::Gone => PlainFacts::GONE,
                    },
                };
                let values = values::read_plain(platform, window.handle, &facts, set)?;
                return Ok(self.read_plain(window, values, found));
            }
            Reached::Node(node) => node,
            Reached::Window(window) => {
                if let Some(facts) = WindowSet::of(set) {
                    let source = Source::Window(&facts);
                    let values = values::read(platform, window.window.handle, source)?;
                    return Ok(self.read_window(window, values, found));
                }
                self.finder(platform).client(&window)?
            }
        };
        node.refresh(|element| platform.refresh(element, &cache_for(set)))?;
        self.read_cached(platform, node, set, found)
    }

    /// A walk up from its subject, with the probes it made.
    fn ancestors(
        &mut self,
        platform: &mut Platform<P>,
        step: &verbatim_protocol::peer::batch::Ancestors,
        found: &mut Found,
    ) -> Answered<Done> {
        let node = match self.one_reached(platform, &step.subject)? {
            Reached::Plain(window, _) => {
                let end = self.finder(platform).plain_end(window.handle);
                return Ok(Done::Ancestors(Ancestry {
                    ancestors: Vec::new(),
                    end,
                    probes: Vec::new(),
                }));
            }
            reached @ (Reached::Node(_) | Reached::Window(_)) => self.fetch(platform, reached)?,
        };
        let cache = cache_for(&step.set);
        let walk = (step.until.as_slice(), step.depth, step.include_subject);
        let mut crossing = self.crossing(&step.verdicts);
        let (nodes, end) = self
            .finder(platform)
            .ancestors(&node, walk, &mut crossing, &cache)?;
        let probes = crossing.probes;
        let ancestors = self.read_all(platform, nodes, &step.set, found)?;
        found.holds |= matches!(end, WalkEnd::Met(_));
        Ok(Done::Ancestors(Ancestry {
            ancestors,
            end,
            probes,
        }))
    }

    fn read_all(
        &mut self,
        platform: &mut Platform<P>,
        nodes: Vec<Node<P>>,
        set: &[PropertyId],
        found: &mut Found,
    ) -> Answered<Vec<NodeRead>> {
        let nodes = nodes.into_iter();
        nodes
            .map(|node| self.read_cached(platform, node, set, found))
            .collect()
    }

    fn read_cached(
        &mut self,
        platform: &mut Platform<P>,
        node: Node<P>,
        set: &[PropertyId],
        found: &mut Found,
    ) -> Answered<NodeRead> {
        let source = Source::Object(node.object(), set);
        let values = values::read(platform, node.window.handle, source)?;
        let window = node.window.clone();
        let id = self.keep(Held::Object(HeldObject::Node(node)));
        found.nodes.push(id);
        found.holds = true;
        Ok(NodeRead {
            node: IdRef::sent(id, Some(window.clone())),
            window,
            values,
        })
    }

    /// Keeps a plain window read, for the answer.
    fn read_plain(
        &mut self,
        window: NodeWindow,
        values: PropertyReads,
        found: &mut Found,
    ) -> NodeRead {
        let id = self.keep(Held::Object(HeldObject::Plain(window.clone())));
        found.nodes.push(id);
        found.holds = true;
        NodeRead {
            node: IdRef::sent(id, Some(window.clone())),
            window,
            values,
        }
    }

    /// Keeps a window's own object read with no fetch, for the answer.
    fn read_window(
        &mut self,
        window: WindowNode,
        values: PropertyReads,
        found: &mut Found,
    ) -> NodeRead {
        let place = window.window.clone();
        let id = self.keep(Held::Object(HeldObject::Window(window)));
        found.nodes.push(id);
        found.holds = true;
        NodeRead {
            node: IdRef::sent(id, Some(place.clone())),
            window: place,
            values,
        }
    }

    /// Visits a node and what is under it.
    fn descend(
        &mut self,
        platform: &mut Platform<P>,
        down: &mut Down<'_>,
        mut node: Node<P>,
        at: At,
        found: &mut Found,
    ) -> Answered<()> {
        let walk = down.walk;
        // A limit past what a list can hold is never reached.
        let limit = usize::try_from(walk.limit).unwrap_or(usize::MAX);
        if down.visited >= walk.nodes || down.nodes.len() >= limit {
            down.complete = false;
            return Ok(());
        }
        if down.repeated {
            return Ok(());
        }
        // A node already visited ends the walk, the text read so far kept:
        // a guard against a tree that loops (`docs/design/security-model.md`,
        // U2), where NVDA's recursion has none.
        if let Some(visited) = visited(platform, &node)?
            && !down.seen.insert(visited)
        {
            tracing::debug!("a walk down met a node it had visited, and ends there");
            down.repeated = true;
            down.complete = false;
            return Ok(());
        }
        down.visited = down.visited.saturating_add(1);
        let mut wanted = down.set.to_vec();
        for matcher in walk.matcher.iter().chain(&walk.prune).chain(&walk.descend) {
            wanted.extend(matcher.properties());
        }
        let cache = cache_for(&wanted);
        if at.depth == 0 {
            node.refresh(|element| platform.refresh(element, &cache))?;
        }
        let source = Source::Object(node.object(), &wanted);
        let values = values::read(platform, node.window.handle, source)?;
        if at.depth > 0
            && let Some(prune) = &walk.prune
            && matches(prune, &values)?
        {
            return Ok(());
        }
        let mut under = At {
            depth: at.depth.saturating_add(1),
            ..at
        };
        let matched = match &walk.matcher {
            Some(matcher) => matches(matcher, &values)?,
            None => true,
        };
        if matched && (at.depth > 0 || walk.include_subject) {
            // The batch's parse bounds the nodes by `MAX_NODES`.
            let Ok(place) = u32::try_from(down.nodes.len()) else {
                tracing::error!(target: DEFECT_TARGET, "a walk's nodes past `u32`");
                return Err(Unanswered::Failed(Failure::Defect));
            };
            down.nodes.push(Descendant {
                node: self.read_cached(platform, node.clone(), down.set, found)?,
                parent: at.parent,
                root: at.root,
            });
            under.parent = Some(place);
        }
        let descends = match (&walk.descend, at.depth) {
            (None, _) | (Some(_), 0) => true,
            (Some(descend), _) => matches(descend, &values)?,
        };
        if at.depth < walk.depth && descends {
            let crossing = down.crossing.as_mut();
            for child in self.children(platform, &node, walk.view, &cache, crossing)? {
                self.descend(platform, down, child, under, found)?;
            }
        }
        Ok(())
    }

    /// A node's children for a walk down: as the tree gives them, or with
    /// `crossing`, each in its own window's API, a child whose window does
    /// not descend from the node's left out, as NVDA's
    /// `IAccessible._get_children` leaves it out
    /// (`NVDAObjects/IAccessible/__init__.py` 1415 to 1417), and a child
    /// window gone as it is crossed left out with it.
    fn children(
        &mut self,
        platform: &mut Platform<P>,
        node: &Node<P>,
        view: View,
        cache: &[UiaPropertyId],
        crossing: Option<&mut Crossing<'_>>,
    ) -> Answered<Vec<Node<P>>> {
        let mut objects = Vec::new();
        match node.object() {
            Object::Uia(element) => {
                let view = match view {
                    View::Raw => platform::Condition::Raw,
                    View::Control => platform::Condition::Control,
                };
                let first = TreeStep::FirstChild;
                let mut next = platform.walk(element, first, &view, cache)?;
                while let Some(child) = next {
                    next = platform.walk(&child, TreeStep::Next, &view, cache)?;
                    objects.push(Object::Uia(child));
                }
            }
            Object::Msaa(object) => {
                let children = platform.object_children(object)?;
                objects.extend(children.into_iter().map(Object::Msaa));
            }
        }
        let mut finder = self.finder(platform);
        let Some(crossing) = crossing else {
            let nodes = objects.into_iter().map(|object| finder.node(object));
            return Ok(nodes.collect::<Result<_, _>>()?);
        };
        let subject = node.window.handle;
        let mut nodes = Vec::new();
        for object in objects {
            let child = match finder.in_its_window(object, subject, crossing, cache) {
                Ok(Some(child)) => child,
                Ok(None) => continue,
                Err(CallError::Gone) => {
                    tracing::debug!(
                        ?subject,
                        "a walk down's child gone as it was read: left out"
                    );
                    continue;
                }
                Err(error @ (CallError::Failed(_) | CallError::Refused | CallError::Defect)) => {
                    return Err(error.into());
                }
            };
            if !finder.descends(child.window.handle, subject) {
                tracing::debug!(window = ?child.window.handle, ?subject,
                    "a walk down's child outside its parent's window: left out");
                continue;
            }
            nodes.push(child);
        }
        Ok(nodes)
    }
}

/// Whether `values` match `matcher`: a property whose read failed has no
/// value for it, as NVDA's getters empty a failed read. The read was made
/// for the matcher, with every property it names, so one missing is a
/// defect.
fn matches(matcher: &Matcher, values: &PropertyReads) -> Answered<bool> {
    matcher.evaluate(&mut |id| {
        let Some(answer) = values.answer(id) else {
            tracing::error!(target: DEFECT_TARGET, ?id, "a matcher's property was not read");
            return Err(Unanswered::Failed(Failure::Defect));
        };
        Ok(match &answer.value {
            Ok(value) => value.clone(),
            Err(AppFailure::TimedOut | AppFailure::Unreadable | AppFailure::Code(_)) => None,
        })
    })
}

/// A walk down the tree, with how far it has come.
struct Down<'a> {
    walk: &'a Walk,
    set: &'a [PropertyId],
    visited: u32,
    /// The nodes visited that have an identity, by it.
    seen: BTreeSet<Visited>,
    /// Whether it met a node it had visited, which ends it.
    repeated: bool,
    complete: bool,
    nodes: Vec<Descendant>,
    /// What it is lent to cross into other windows, none for a raw walk.
    crossing: Option<Crossing<'a>>,
}

/// What identifies a node a walk down has visited, where it has an
/// identity with no call into its application: a UI Automation element's
/// runtime id, or an MSAA object's own event ids. An MSAA object reached
/// from another has none, and only the walk's cap bounds a walk through
/// such objects (`docs/design/security-model.md`, U2).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Visited {
    Uia(Vec<i32>),
    Msaa(MsaaIds),
}

/// The identity of `node`, `None` for one with none.
fn visited<P: Apis>(platform: &mut Platform<P>, node: &Node<P>) -> Answered<Option<Visited>> {
    Ok(match node.object() {
        Object::Uia(element) => {
            let key = platform.runtime_id(element)?;
            Some(Visited::Uia(RuntimeId::from(key).0))
        }
        Object::Msaa(object) => object.event_ids().map(Visited::Msaa),
    })
}

/// Where a walk down the tree is.
#[derive(Clone, Copy)]
struct At {
    root: u32,
    parent: Option<u32>,
    depth: u32,
}
