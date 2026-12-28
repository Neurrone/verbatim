//! The step executor: runs a batch's steps through a [`Platform`], one
//! segment after another. The steps over a text are in `execute/text.rs`.

#[cfg(test)]
mod calls_tests;
mod edit_text;
mod formatted;
mod program_reads;
#[cfg(test)]
mod programs_tests;
#[cfg(test)]
mod reads_tests;
mod record;
#[cfg(test)]
mod steps_tests;
mod text;
mod walks;

pub(crate) use self::formatted::fields;
pub use self::program_reads::Misread;
use self::program_reads::ProgramReads;
use self::text::UiaPlaces;
pub(crate) use self::text::order_of;
pub use self::text::{CaretRead, FormattedRead, MoveRead, Raw, TextRead, VisibleRead};
pub(crate) use self::walks::SubtreeWalk;
pub use crate::text::{RangeRead, Unit, char_count, range_text, reads_ahead, text_range_unit};

use std::sync::Arc;

use verbatim_log::{self as log, Category};
use verbatim_model::WindowHandle;
use verbatim_protocol::peer::AppFailure;
use verbatim_protocol::peer::NodeWindow;
use verbatim_protocol::peer::batch::Point;
use verbatim_protocol::peer::batch::{
    Batch, Before, Done, Holds, Missing, Op, Order, StepOutcome, StepPlace, StepRefusal, Verdict,
    When,
};
use verbatim_protocol::peer::walk_answers::{ReaderNodeAnswer, ReaderTested};
use verbatim_protocol::peer::{
    Failure, Follow, Id, Matcher, Named, NamesIds, NodeApi, NodeRef, PropertyReads, ReadSet,
    ReaderNodeRef,
};

use crate::arena::{self, Arena, Held, HeldObject, Names, Node, NotHeld, WindowNode};
use crate::event::named_programs;
use crate::node::{AnswerPrograms, Crossing, Finder, PlainNow, Reached};
use crate::platform::Apis;
use crate::platform::{
    Abandoned, CallError, PlainFacts, PlainRead, Platform, UnopenedElement, Windows as _,
};
use crate::run::{FollowedElement, Found, Of, Opened, Run};
use verbatim_windows_calls::api::Missed;
use verbatim_windows_calls::api::uia::UiaPropertyId;

use crate::edit::EditRead;
use crate::text::Miss;
use crate::values::{self, Object, Source, WindowSet, cache_for};

/// What an element is fetched with when its step reads nothing of it: the
/// window it is, which places it.
const OWN_WINDOW: [UiaPropertyId; 1] = [values::uia::NATIVE_WINDOW];

/// What a follow of `follow` finds to register on: its element, and the
/// element followed with it, each with its nearest window. A follow names
/// UI Automation elements alone; the listener hears the events of MSAA
/// objects.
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
        let held = finder
            .arena
            .node(&ReaderNodeRef::Uia(followed.clone()), names);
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
        CallError::Gone(_) => GONE,
        error @ (CallError::Failed(_)
        | CallError::Refused
        | CallError::Defect
        | CallError::Missed(_)) => Unanswered::from(error),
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
    /// What its steps have read of an edit control, read once for them all.
    pub(crate) edit: Option<EditRead>,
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

/// Why a step, or a follow's opening, has no answer.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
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
    /// and no step answers it, since no message carries it.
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
            CallError::Gone(_) => Self::NotThere(Missing::Object),
            CallError::Failed(why) => Self::Failed(Failure::Call(why)),
            CallError::Refused => Self::Abandoned,
            // Only a replay misses, and its judge fails it for the miss; no
            // outcome carries a miss, so the step's answer departs.
            CallError::Defect | CallError::Missed(_) => Self::Failed(Failure::Defect),
        }
    }
}

impl From<Missed> for Unanswered {
    fn from(miss: Missed) -> Self {
        CallError::Missed(miss).into()
    }
}

impl From<Miss> for Unanswered {
    fn from(miss: Miss) -> Self {
        match miss {
            Miss::NoSuchUnit => Self::Refused(StepRefusal::NoSuchUnit),
            Miss::NoText => Self::Refused(StepRefusal::NoText),
            Miss::NoLine => Self::Failed(Failure::NoUnit),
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
    ///
    /// # Errors
    ///
    /// Only a replayed clock read the recording does not hold.
    pub fn may_act(&self, platform: &mut Platform<P>) -> Result<bool, P::Miss> {
        Ok(match self.run.deadline {
            Some(due) => platform.now()? <= due,
            None => true,
        })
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
            // Only a step that acts reads the clock.
            let may = match acts(step).then(|| self.may_act(platform)) {
                None => true,
                Some(Ok(may)) => may,
                Some(Err(miss)) => {
                    // A replayed read the recording lacks, which its source
                    // listed: nothing is acted on a time not read.
                    let _: Missed = miss.into();
                    self.run.fail_rest(Failure::Defect);
                    return Ok(());
                }
            };
            if !may {
                log::handled!(
                    Category::Uia,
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
            log::handled!(
                Category::Uia,
                ?why,
                step = self.run.place(),
                "a step failed"
            );
        }
        if let Of::Listener(programs) = &mut self.run.of {
            let reads = &self.run.reads;
            outcome.names_ids(&mut |named| {
                if let Some(window) = named.window() {
                    named_programs(programs, &window, reads);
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
        subject: Named<'_>,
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

    /// The range of the selection a comparison takes as the earlier one,
    /// for a remote program that compares with it.
    ///
    /// # Errors
    ///
    /// [`Unfound`] when it is not held.
    pub fn import_before(&self, before: &Before) -> Result<P::Range, Unfound> {
        self.range_before(before).map_err(Unfound)
    }

    /// The range of the selection the caret read at `after`, a step already
    /// answered, kept, for a remote program that compares it.
    ///
    /// # Errors
    ///
    /// [`Unfound`] when it is not held.
    pub fn import_after(&self, after: StepPlace) -> Result<P::Range, Unfound> {
        self.range_after(after).map_err(Unfound)
    }

    /// Answers the segment's next steps from what a remote program read of
    /// the text of `of` for its steps `first` through `last`, parsed once
    /// against them ([`ProgramReads::parse`]), each by the assembly its
    /// calls' read takes ([`Raw`]), a text with its formatting by one that goes
    /// on with what the program left; `stopped` says whether the program
    /// stopped before its last step.
    ///
    /// # Errors
    ///
    /// The [`Misread`] that makes the reads no answer of these steps; then
    /// no step is answered.
    pub fn take_program_reads(
        &mut self,
        platform: &mut Platform<P>,
        of: &Imported<P>,
        (first, last): (usize, usize),
        reads: Vec<Raw<P::Range, P::Element>>,
        stopped: bool,
    ) -> Result<(), Misread> {
        let batch = Arc::clone(&self.run.batch);
        let next = self.run.place();
        let reads = ProgramReads::parse(batch.steps(), next, (first, last), reads, stopped)?;
        let steps = batch.steps().iter().skip(first);
        for (step, raw) in steps.zip(reads.reads) {
            let mut found = Found::default();
            let window = of.0.window.clone();
            let raw = match (step, raw) {
                (Op::ReadTextWithFormatting(step), Raw::Formatted(read)) => {
                    let read = self.formatted_by_program(platform, &of.0, step, *read, &mut found);
                    match read {
                        Ok(read) => {
                            let done = StepOutcome::Done(Done::ReadTextWithFormatting(read));
                            self.answer(done, found);
                            continue;
                        }
                        // The calls answer it and the steps after it, or meet the
                        // refusal again.
                        Err(why) => {
                            log::handled!(
                                Category::Uia,
                                ?why,
                                "a program's read of a text is not answered; its step runs by calls"
                            );
                            return Ok(());
                        }
                    }
                }
                (_, raw) => raw,
            };
            let outcome = match self.assemble::<UiaPlaces, _>(step, window, raw, &mut found) {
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
    pub fn read_by_calls(
        &mut self,
        platform: &mut Platform<P>,
    ) -> Result<Raw<P::Range, P::Element>, Unfound> {
        let batch = Arc::clone(&self.run.batch);
        let step = batch.steps().get(self.run.place());
        let step = step.ok_or(Unfound(Unanswered::Skipped))?;
        self.gather(platform, step)
            .map(|(_, raw)| raw)
            .map_err(Unfound)
    }

    /// What a walk of this run is lent, with Core's standing `verdicts`.
    fn crossing<'v>(&self, verdicts: &'v [Verdict]) -> Crossing<'v, P> {
        Crossing {
            verdicts,
            stops_at_msaa: self.run.stops_at_msaa(),
            probes: Vec::new(),
            client: None,
            role: None,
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
    fn take_focus(&mut self, platform: &mut Platform<P>, subject: Named<'_>) -> Answered<()> {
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
                Done::Read(self.read_named(platform, step.subject.named(), &step.set, found)?)
            }
            Op::Test(step) => {
                let set = step.matcher.reads();
                let node = self.read_named(platform, step.subject.named(), &set, found)?;
                let matched = matches(&step.matcher, NodeApi::of(&node.node), &node.values)?;
                found.holds = matched;
                Done::Test(ReaderTested { matched, node })
            }
            Op::PathFrom(walk) => {
                let batch = self.batch();
                self.path_from(platform, walk, &batch, found)?
            }
            Op::UiaControllerFor(walk) => self.controller_for(platform, walk, found)?,
            Op::Ancestors(walk) => {
                let batch = self.batch();
                self.ancestors(platform, walk, &batch, found)?
            }
            Op::Subtree(walk) => {
                let batch = self.batch();
                Done::Subtree(self.subtree(platform, walk, &batch, found)?)
            }
            Op::Resume(walk) => {
                let batch = self.batch();
                Done::Resume(self.resume(platform, walk, &batch, found)?)
            }
            Op::IsOneOf(step) => {
                let which = match self.one_reached(platform, step.subject.named(), &OWN_WINDOW)? {
                    Reached::Plain(window, _) => self.plain_one_of(window.handle, step)?,
                    reached @ (Reached::Fetched(_) | Reached::Node(_) | Reached::Window(_)) => {
                        let node = self.fetch(platform, reached)?;
                        self.is_one_of(platform, &node, step)?
                    }
                };
                found.holds = which.is_some();
                Done::IsOneOf(which)
            }
            Op::TakeFocus(step) => {
                Done::TakeFocus(self.take_focus(platform, step.subject.named())?)
            }
            Op::ReadTextWithFormatting(step) => {
                let node = self.one(platform, step.subject.named())?;
                Done::ReadTextWithFormatting(self.read_formatted(platform, &node, step, found)?)
            }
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
            let known = match self.arena.node(name, self.names) {
                Ok(HeldObject::Node(known)) => known,
                Ok(HeldObject::Window(known)) => match self.finder(platform).client(&known) {
                    Ok(known) => known,
                    Err(CallError::Gone(_)) => continue,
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
            match self.arena.node(name, self.names) {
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

    fn one(&mut self, platform: &mut Platform<P>, subject: Named<'_>) -> Answered<Node<P>> {
        let first = self.subjects(platform, subject)?.into_iter().next();
        first.ok_or(Unanswered::NotThere(Missing::Object))
    }

    /// What a subject names first, a window's object not fetched, and an
    /// element that is fetched with `cache`.
    fn one_reached(
        &mut self,
        platform: &mut Platform<P>,
        subject: Named<'_>,
        cache: &[UiaPropertyId],
    ) -> Answered<Reached<P>> {
        let first = self.reached(platform, subject, cache)?.into_iter().next();
        first.ok_or(Unanswered::NotThere(Missing::Object))
    }

    /// The objects a subject names, a window's own fetched.
    fn subjects(
        &mut self,
        platform: &mut Platform<P>,
        subject: Named<'_>,
    ) -> Answered<Vec<Node<P>>> {
        let reached = self.reached(platform, subject, &OWN_WINDOW)?;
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
            Reached::Fetched(node) | Reached::Node(node) => Ok(node),
            Reached::Window(window) => Ok(self.finder(platform).client(&window)?),
            Reached::Plain(..) => Err(UNSUPPORTED),
        }
    }

    /// What a subject names, a window's own object not fetched, and an element
    /// that is fetched with `cache`, which holds its own window.
    fn reached(
        &mut self,
        platform: &mut Platform<P>,
        subject: Named<'_>,
        cache: &[UiaPropertyId],
    ) -> Answered<Vec<Reached<P>>> {
        let found = match subject {
            Named::Node(name) => {
                let held = self.arena.node(&name, self.names);
                return Ok(vec![reach(&mut self.finder(platform), held)?]);
            }
            Named::Token(name) => {
                let held = self.arena.object(name.id(), self.names);
                return Ok(vec![reach(&mut self.finder(platform), held)?]);
            }
            Named::Earlier { place, item: None } => {
                let nodes = self.earlier(place)?.nodes.iter();
                return nodes.map(|id| self.kept(*id)).collect();
            }
            Named::Earlier {
                place,
                item: Some(item),
            } => {
                let nodes = &self.earlier(place)?.nodes;
                let id = usize::try_from(item).ok().and_then(|item| nodes.get(item));
                let id = *id.ok_or(Unanswered::NotThere(Missing::Object))?;
                return Ok(vec![self.kept(id)?]);
            }
            Named::MsaaEvent { ids, redirect } => {
                self.finder(platform).msaa(ids, redirect).map(Reached::Node)
            }
            Named::UiaWindow(window) => self
                .finder(platform)
                .uia_window(window, cache)
                .map(Reached::Fetched),
            Named::MsaaWindow(window) => self
                .finder(platform)
                .msaa_window(window)
                .map(Reached::Window),
            Named::Focus => self.finder(platform).focus(cache).map(Reached::Fetched),
            Named::Plain(window) => self
                .finder(platform)
                .plain(window)
                .map(|(window, facts)| Reached::Plain(window, PlainNow::Read(facts))),
        };
        Ok(vec![found?])
    }

    /// What an earlier step found.
    fn earlier(&self, of: StepPlace) -> Answered<&Found> {
        self.run
            .found(of)?
            .ok_or(Unanswered::NotThere(Missing::Object))
    }

    /// Reads `set` of what `subject` names, for the answer ([`Self::read`]).
    fn read_named(
        &mut self,
        platform: &mut Platform<P>,
        subject: Named<'_>,
        set: &ReadSet<NodeRef>,
        found: &mut Found,
    ) -> Answered<ReaderNodeAnswer<NodeRef>> {
        let cache = cache_for(&set.of_uia());
        let reached = self.one_reached(platform, subject, &cache)?;
        self.read(platform, reached, set, found)
    }

    /// Reads an object for the answer, an element's properties together, one
    /// just fetched having been fetched with them. A
    /// window's own object is fetched only when a property in `set` needs
    /// it, not for the window's facts alone, nor for an empty set.
    fn read(
        &mut self,
        platform: &mut Platform<P>,
        reached: Reached<P>,
        set: &ReadSet<NodeRef>,
        found: &mut Found,
    ) -> Answered<ReaderNodeAnswer<NodeRef>> {
        let mut node = match reached {
            Reached::Plain(window, now) => {
                let facts = match now {
                    PlainNow::Read(facts) => facts,
                    PlainNow::Held => match platform.plain(window.handle)? {
                        PlainRead::Found(facts) => facts,
                        // NVDA's answer for a dead handle.
                        PlainRead::Gone => PlainFacts::GONE,
                    },
                };
                let values = values::read_plain(platform, window.handle, &facts, set.commons())?;
                return Ok(self.read_plain(window, values, found));
            }
            Reached::Fetched(node) => return self.read_cached(platform, node, set, found),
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
        node.refresh(|element| platform.refresh(element, &cache_for(&set.of_uia())))?;
        self.read_cached(platform, node, set, found)
    }

    fn read_cached(
        &mut self,
        platform: &mut Platform<P>,
        node: Node<P>,
        set: &ReadSet<NodeRef>,
        found: &mut Found,
    ) -> Answered<ReaderNodeAnswer<NodeRef>> {
        let source = Source::Object(node.object(), set);
        let values = values::read(platform, node.window.handle, source)?;
        let window = node.window.clone();
        Ok(self.answer_node(HeldObject::Node(node), window, values, found))
    }

    /// Keeps a plain window read, for the answer.
    fn read_plain(
        &mut self,
        window: NodeWindow,
        values: PropertyReads,
        found: &mut Found,
    ) -> ReaderNodeAnswer<NodeRef> {
        self.answer_node(HeldObject::Plain(window.clone()), window, values, found)
    }

    /// Keeps a window's own object read with no fetch, for the answer.
    fn read_window(
        &mut self,
        window: WindowNode,
        values: PropertyReads,
        found: &mut Found,
    ) -> ReaderNodeAnswer<NodeRef> {
        let place = window.window.clone();
        self.answer_node(HeldObject::Window(window), place, values, found)
    }

    /// Keeps `held`, read in `window` with `values`, for the answer, under
    /// a reference of its object's API.
    fn answer_node(
        &mut self,
        held: HeldObject<P>,
        window: NodeWindow,
        values: PropertyReads,
        found: &mut Found,
    ) -> ReaderNodeAnswer<NodeRef> {
        let reference = arena::reference(&held);
        let id = self.keep(Held::Object(held));
        found.nodes.push(id);
        found.holds = true;
        ReaderNodeAnswer {
            node: reference(id, Some(window)),
            values,
        }
    }
}

/// Whether `values` match `matcher`: a property whose read failed has no
/// value for it, as NVDA's getters empty a failed read. The read was made
/// for the matcher, with every property it names, so one missing is a
/// defect.
fn matches(matcher: &Matcher, api: NodeApi, values: &PropertyReads) -> Answered<bool> {
    matcher.evaluate(api, &mut |id| {
        let Some(answer) = values.answer(id) else {
            log::defect!(Category::Uia, ?id, "a matcher's property was not read");
            return Err(Unanswered::Failed(Failure::Defect));
        };
        Ok(match &answer.value {
            Ok(value) => value.clone(),
            Err(AppFailure::TimedOut | AppFailure::Unreadable | AppFailure::Code(_)) => None,
        })
    })
}
