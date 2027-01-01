//! A batch on its way through a reader: its steps in order, what each has
//! answered, and the objects kept for it. The root holds it between jobs and
//! a worker while one runs.

use std::collections::BTreeSet;
use std::sync::Arc;

use verbatim_log::{self as log, Category};
use verbatim_model::objects::{ElementKey, FollowGroup};
use verbatim_model::{TraceId, WindowHandle};
use verbatim_protocol::peer::Named;
use verbatim_protocol::peer::batch::{Batch, Done, Op, PointOf, StepOutcome, StepPlace};
use verbatim_protocol::peer::{Failure, Id, NamesIds, RequestHead, RequestNumber, Time};
use verbatim_rule_types::{RulesGeneration, WindowRules};

use crate::arena::ReadIn;
use crate::event::Programs;
pub use crate::node::AnswerPrograms;

/// What a later step may name of a step.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default)]
pub(crate) struct Found {
    pub(crate) nodes: Vec<Id>,
    pub(crate) points: Vec<(PointOf, Id)>,
    /// Whether a test of it holds.
    pub(crate) holds: bool,
}

/// An element an outpost follows, by its key, since the registration thread
/// finds the element itself ([`crate::registration::Registrar::follow`]),
/// with its nearest window as the worker
/// read it when it opened the follow. A follow hears only its element's own
/// events (`TreeScope_Element`), so its callbacks judge each by this window
/// and make no call into the application to find it.
#[derive(serde::Serialize, serde::Deserialize, Debug)]
pub struct FollowedElement {
    /// The element's key.
    pub key: ElementKey,
    /// Its nearest window.
    pub window: WindowHandle,
}

/// What a follow registers on: the focus, and the parent followed with it,
/// which the registration thread finds from the focus.
#[derive(serde::Serialize, serde::Deserialize, Debug)]
pub struct Followed {
    /// The focus.
    pub focus: FollowedElement,
    /// Its parent, where the follow names one and it is still there.
    pub parent: Option<FollowedElement>,
}

/// What a follow found to register on.
#[derive(serde::Serialize, serde::Deserialize, Debug)]
pub struct Opened {
    /// What to register on, none for a focus whose events another reader
    /// hears.
    pub followed: Option<Followed>,
    /// Its group.
    pub group: FollowGroup,
}

/// The rules a run is judged by: its reader's as it took the run's message,
/// whatever it is given since. Written as their generation, which the reader
/// was sent whole, so that no hand-off grows with the rules.
#[derive(Debug)]
pub struct Judging(Arc<WindowRules>);

impl serde::Serialize for Judging {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.generation.serialize(serializer)
    }
}

/// A batch with what it has answered so far: `R` is what it holds of its
/// reader's rules. A worker is given one that holds them, and gives one back
/// that names their generation ([`Self::returned`]), to which the root gives
/// the rules again ([`Run::judged_by`]).
#[derive(serde::Serialize, serde::Deserialize, Debug)]
pub struct Run<R = Judging> {
    /// Its request.
    pub number: RequestNumber,
    /// The trace it is asked for.
    pub trace: TraceId,
    pub(crate) batch: Arc<Batch>,
    /// What its steps name.
    ids: Vec<Id>,
    /// When Core stops awaiting it: a step that acts does not run later.
    pub(crate) deadline: Option<Time>,
    /// Each step answered so far, in order, with what it found: read back in a
    /// restore's scope alone, since [`Self::brought`] makes a [`ReadIn`] of each
    /// window it names.
    #[serde(deserialize_with = "restored_answers")]
    answered: Vec<(StepOutcome, Found)>,
    /// Every object kept for it. As it finishes, those its outcomes name are
    /// Core's, and the others are released ([`Self::unnamed`]).
    pub(crate) kept: Vec<Id>,
    /// Which reader's it is.
    pub(crate) of: Of,
    /// The rules it is judged by to its end.
    rules: R,
    /// The programs it has read, so that it reads each process once. The
    /// platform holds them while a job runs it ([`Self::take_reads`]).
    reads: AnswerPrograms,
}

/// Which reader's a run is, with what only that reader's has.
#[derive(serde::Serialize, serde::Deserialize, Debug)]
pub(crate) enum Of {
    /// The listener's, which alone tells Core of programs: those the windows
    /// its outcomes name are served by and of.
    Listener(Programs),
    /// An outpost's.
    Outpost,
}

impl Run {
    /// An outpost's batch with every step still to run, which judges by
    /// `rules` and knows the programs `reads` holds.
    #[must_use]
    pub fn new(
        head: RequestHead,
        batch: Batch,
        rules: Arc<WindowRules>,
        reads: AnswerPrograms,
    ) -> Self {
        let judging = (rules, reads);
        Self::begun(head, batch, Of::Outpost, judging)
    }

    fn begun(
        head: RequestHead,
        mut batch: Batch,
        of: Of,
        (rules, reads): (Arc<WindowRules>, AnswerPrograms),
    ) -> Self {
        let RequestHead {
            number,
            deadline,
            trace,
        } = head;
        let mut ids = Vec::new();
        batch.names_ids(&mut |named| ids.push(named.id()));
        Self {
            number,
            trace,
            batch: Arc::new(batch),
            ids,
            deadline,
            answered: Vec::new(),
            kept: Vec::new(),
            of,
            rules: Judging(rules),
            reads,
        }
    }

    /// The listener's batch, with every step still to run: it reads the
    /// programs of the windows its outcomes name, each of which the listener
    /// tells Core of before the answer that names it.
    #[must_use]
    pub fn reading_owners(head: RequestHead, batch: Batch, rules: Arc<WindowRules>) -> Self {
        let of = Of::Listener(Programs::new());
        let judging = (rules, AnswerPrograms::default());
        Self::begun(head, batch, of, judging)
    }

    /// The rules it judges by.
    #[must_use]
    pub const fn rules(&self) -> &Arc<WindowRules> {
        &self.rules.0
    }

    /// The run as its worker gives it back.
    #[must_use]
    pub fn returned(self) -> Run<RulesGeneration> {
        let generation = self.rules.0.generation;
        self.with(generation)
    }
}

/// A test's run, which names only what the test is about.
#[cfg(any(test, feature = "rig"))]
impl Run {
    /// An outpost's run of `batch`, numbered `number`, with no deadline, by rules
    /// that hold none, and knowing no program.
    #[must_use]
    pub fn of_test(number: u64, batch: Batch) -> Self {
        use verbatim_protocol::peer::fixtures::{head, held_rules};
        let reads = AnswerPrograms::default();
        Self::new(head(number), batch, held_rules(), reads)
    }

    /// The same, due by `deadline`.
    #[must_use]
    pub fn due(self, deadline: Option<Time>) -> Self {
        Self { deadline, ..self }
    }

    /// The same, judging by `rules`.
    #[must_use]
    pub fn by_rules(self, rules: Arc<WindowRules>) -> Self {
        let rules = Judging(rules);
        Self { rules, ..self }
    }

    /// The same, knowing the programs `reads` holds.
    #[must_use]
    pub fn knowing(self, reads: AnswerPrograms) -> Self {
        Self { reads, ..self }
    }
}

impl Run<RulesGeneration> {
    /// The run, to go on by `rules`, those its worker was given it with.
    ///
    /// # Errors
    ///
    /// The run itself, whose rules are not those.
    pub fn judged_by(self, rules: Option<Arc<WindowRules>>) -> Result<Run, Box<Self>> {
        match rules {
            Some(rules) if rules.generation == self.rules => Ok(self.with(Judging(rules))),
            Some(_) | None => Err(Box::new(self)),
        }
    }
}

impl<R> Run<R> {
    /// Takes the programs it has read, for the platform that runs its next job.
    pub(crate) fn take_reads(&mut self) -> AnswerPrograms {
        std::mem::take(&mut self.reads)
    }

    /// Gives it the programs read by the end of a job of its.
    pub(crate) fn give_reads(&mut self, reads: AnswerPrograms) {
        self.reads = reads;
    }

    /// The same run, which holds `rules`.
    fn with<S>(self, rules: S) -> Run<S> {
        Run {
            number: self.number,
            trace: self.trace,
            batch: self.batch,
            ids: self.ids,
            deadline: self.deadline,
            answered: self.answered,
            kept: self.kept,
            of: self.of,
            rules,
            reads: self.reads,
        }
    }

    /// Takes the processes the windows its outcomes name have as their
    /// owners, which its root knows before it is answered; none for a run
    /// that reads none.
    pub fn take_programs(&mut self) -> Programs {
        match &mut self.of {
            Of::Listener(programs) => std::mem::take(programs),
            Of::Outpost => Programs::new(),
        }
    }

    /// Whether its walks stop at a window read through MSAA: the listener's
    /// do, the run that reads owners, since an outpost completes the walk
    /// (ADR 0003, "A UI Automation focus read").
    pub(crate) const fn stops_at_msaa(&self) -> bool {
        matches!(self.of, Of::Listener(_))
    }

    /// The ids its steps name.
    #[must_use]
    pub fn ids(&self) -> &[Id] {
        &self.ids
    }

    /// Whether a step reads a window as NVDA's plain `Window`, which the
    /// focus listener's plain worker runs.
    #[must_use]
    pub fn names_plain(&self) -> bool {
        let steps = self.batch.steps().iter();
        steps
            .into_iter()
            .any(|op| matches!(op.subject(), Some(Named::Plain(_))))
    }

    /// Its next step, `None` once every one has an outcome.
    #[must_use]
    pub fn next(&self) -> Option<&Op> {
        let step = self.batch.steps().get(self.answered.len())?;
        Some(step)
    }

    /// Whether a step has an outcome.
    #[must_use]
    pub const fn has_begun(&self) -> bool {
        !self.answered.is_empty()
    }

    /// How an earlier step holds for a later one: what is not there does not,
    /// and `None` when nothing is known, since it was refused, failed or was
    /// skipped.
    ///
    /// # Errors
    ///
    /// [`Unreached`] for a place no step has answered.
    pub(crate) fn holds(&self, on: StepPlace) -> Result<Option<bool>, Unreached> {
        let (outcome, found) = self.answered(on)?;
        Ok(holds(outcome, found.holds))
    }

    /// The outcome at an earlier step's place. The batch's parse names
    /// only earlier places, so a place no step has answered is a defect,
    /// logged here.
    fn answered(&self, on: StepPlace) -> Result<&(StepOutcome, Found), Unreached> {
        self.answered.get(usize::from(on.0)).ok_or_else(|| {
            log::defect!(
                Category::Uia,
                place = on.0,
                "a step named a place no step has answered"
            );
            Unreached
        })
    }

    /// The place of its next step.
    #[must_use]
    pub const fn place(&self) -> usize {
        self.answered.len()
    }

    /// Gives the next step its outcome.
    pub(crate) fn answer(&mut self, outcome: StepOutcome) {
        self.answer_with(outcome, Found::default());
    }

    /// Gives the next step the outcome a worker gave it, for which the
    /// worker kept `kept`, and whose test holds as `holds` says: what a
    /// test's message from a worker carries ([`crate::rig`]).
    #[cfg(feature = "rig")]
    pub fn answer_kept(&mut self, outcome: StepOutcome, kept: &[Id], holds: bool) {
        let found = Found {
            nodes: kept.to_vec(),
            points: Vec::new(),
            holds,
        };
        self.kept.extend_from_slice(kept);
        self.answer_with(outcome, found);
    }

    /// Notes `program` as the owner of a window an outcome names, as a worker
    /// reads it for a run that reads owners: what a test's message from a
    /// worker carries ([`crate::rig`]).
    ///
    /// # Errors
    ///
    /// [`ReadsNoOwners`] for a run that reads none, an outpost's, which no
    /// worker would note an owner for.
    #[cfg(feature = "rig")]
    pub fn read_owner(
        &mut self,
        program: verbatim_protocol::peer::Program,
    ) -> Result<(), ReadsNoOwners> {
        match &mut self.of {
            Of::Listener(programs) => {
                programs.insert(program);
                Ok(())
            }
            Of::Outpost => Err(ReadsNoOwners),
        }
    }

    pub(crate) fn answer_with(&mut self, outcome: StepOutcome, found: Found) {
        self.answered.push((outcome, found));
    }

    /// Fails every step still to run, so.
    pub fn fail_rest(&mut self, why: Failure) {
        while self.next().is_some() {
            self.fail_next(why);
        }
    }

    /// Fails the next step, so: the one outcome another crate gives a step, which
    /// names no window.
    ///
    /// ```
    /// use verbatim_protocol::peer::Failure;
    /// use verbatim_reader_rules::run::Run;
    ///
    /// fn stopped(run: &mut Run) {
    ///     run.fail_next(Failure::Defect);
    /// }
    /// ```
    ///
    /// Any other could name a window that nothing was read in:
    ///
    /// ```compile_fail,E0624
    /// use verbatim_protocol::peer::batch::StepOutcome;
    /// use verbatim_reader_rules::run::Run;
    ///
    /// fn invented(run: &mut Run, outcome: StepOutcome) {
    ///     run.answer(outcome);
    /// }
    /// ```
    pub fn fail_next(&mut self, why: Failure) {
        self.answer(StepOutcome::Failed(why));
    }

    /// What the step at `of` found, `None` unless it was done.
    ///
    /// # Errors
    ///
    /// [`Unreached`] for a place no step has answered.
    pub(crate) fn found(&self, of: StepPlace) -> Result<Option<&Found>, Unreached> {
        Ok(match self.answered(of)? {
            (StepOutcome::Done(_), found) => Some(found),
            (
                StepOutcome::Refused(_)
                | StepOutcome::NotThere(_)
                | StepOutcome::Failed(_)
                | StepOutcome::Skipped,
                _,
            ) => None,
        })
    }

    /// The selection a done `Caret` at `of` kept, `None` when it is not
    /// done.
    pub(crate) fn held_selection(&self, of: StepPlace) -> Result<Option<Id>, Unreached> {
        Ok(match self.answered(of)? {
            (StepOutcome::Done(Done::Caret(at)), _) => Some(at.held.id()),
            _ => None,
        })
    }

    /// Takes the objects kept for it that no outcome names, for the worker
    /// that has them to release.
    pub fn unnamed(&mut self) -> Vec<Id> {
        let mut named = BTreeSet::new();
        for (outcome, _) in &mut self.answered {
            outcome.names_ids(&mut |brought| {
                named.insert(brought.id());
            });
        }
        self.kept.extract_if(.., |id| !named.contains(id)).collect()
    }

    /// Everything it holds, to release when its answer is not to be sent.
    #[must_use]
    pub fn leavings(self) -> Vec<Id> {
        self.kept
    }

    /// What its outcomes name, each with the window it was read in, `None` for
    /// one read in no window: what its root keeps of it.
    pub fn brought(&mut self) -> Vec<(Id, Option<ReadIn>)> {
        let mut brought = Vec::new();
        for (outcome, _) in &mut self.answered {
            outcome.names_ids(&mut |named| {
                brought.push((named.id(), named.window().map(ReadIn::found)));
            });
        }
        brought
    }

    /// What it answers.
    #[must_use]
    pub fn finish(self) -> Vec<StepOutcome> {
        let answered = self.answered.into_iter();
        answered.map(|(outcome, _)| outcome).collect()
    }
}

/// Reads the steps' outcomes back, in a restore's scope alone.
fn restored_answers<'de, D: serde::Deserializer<'de>>(
    deserializer: D,
) -> Result<Vec<(StepOutcome, Found)>, D::Error> {
    crate::saved::in_restore::<D::Error>()?;
    serde::Deserialize::deserialize(deserializer)
}

/// A test noted an owner for a run that reads none ([`Run::read_owner`]).
#[cfg(feature = "rig")]
#[derive(Debug, PartialEq, Eq)]
pub struct ReadsNoOwners;

/// How a step that came to `outcome` holds for a later step's condition,
/// `found` being whether its test held: what is not there does not, and
/// nothing is known of a step refused, failed or skipped.
const fn holds(outcome: &StepOutcome, found: bool) -> Option<bool> {
    match outcome {
        StepOutcome::Done(_) => Some(found),
        StepOutcome::NotThere(_) => Some(false),
        StepOutcome::Refused(_) | StepOutcome::Failed(_) | StepOutcome::Skipped => None,
    }
}

/// Whether a condition lets its step run, its test holding as `holds`
/// says: a test of which nothing is known lets it run neither plain nor
/// negated.
pub(crate) fn lets_run(holds: Option<bool>, negated: bool) -> bool {
    holds.is_some_and(|holds| holds != negated)
}

/// A step's place that no outcome is at, which only a defect names.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Unreached;

#[cfg(test)]
mod tests {
    use verbatim_protocol::peer::batch::{Done, Missing, StepOutcome};
    use verbatim_protocol::peer::{AppFailure, Failure};

    use super::{holds, lets_run};

    /// A condition runs its step only when its test is known: done and
    /// holding, done and not holding, or not there, which does not hold,
    /// each against its negation; a step refused, failed or skipped is
    /// known neither way, so neither runs.
    #[test]
    fn a_step_runs_only_for_a_condition_known_to_hold() {
        let done = StepOutcome::Done(Done::IsOneOf(None));
        let not_there = StepOutcome::NotThere(Missing::Object);
        let failed = StepOutcome::Failed(Failure::Call(AppFailure::TimedOut));
        let cases = [
            (&done, true, [true, false]),
            (&done, false, [false, true]),
            (&not_there, true, [false, true]),
            (&failed, true, [false, false]),
            (&StepOutcome::Skipped, true, [false, false]),
        ];
        for (outcome, found, runs) in cases {
            let known = holds(outcome, found);
            let both = [false, true].map(|negated| lets_run(known, negated));
            assert_eq!(both, runs, "{outcome:?} found {found}");
        }
    }

    /// A test may note an owner only for a run that reads owners, a
    /// listener's: an outpost's refuses it, so the test sees its mistake.
    #[cfg(feature = "rig")]
    #[test]
    fn an_owner_is_noted_only_for_a_run_that_reads_owners() {
        use verbatim_protocol::peer::batch::{Batch, BatchStep, Op, Read, ReadSet};
        use verbatim_protocol::peer::fixtures;
        use verbatim_protocol::peer::fixtures::focus_subject;
        use verbatim_protocol::peer::fixtures::head;

        use super::{ReadsNoOwners, Run};

        let program = fixtures::program(fixtures::RUN);
        let focus = || {
            Op::Read(BatchStep::boxed(Read {
                subject: focus_subject(),
                set: ReadSet::new(),
            }))
        };
        let batch = || Batch::new(vec![focus()], Vec::new()).expect("a well-formed batch");
        let mut outposts = Run::of_test(1, batch());
        assert_eq!(outposts.read_owner(program.clone()), Err(ReadsNoOwners));
        let mut listeners = Run::reading_owners(
            head(2),
            batch(),
            verbatim_protocol::peer::fixtures::held_rules(),
        );
        assert_eq!(listeners.read_owner(program), Ok(()));
    }
}
