//! A batch on its way through a reader: its steps in order, what each has
//! answered, and the objects kept for it. The root holds it between jobs and
//! a worker while one runs.

use std::collections::BTreeSet;
use std::sync::Arc;

use verbatim_model::WindowHandle;
use verbatim_model::peer::batch::{
    Batch, Followed, Holds, Op, PointOf, StepOutcome, StepPlace, StepRefusal,
};
use verbatim_model::peer::{Bound, Id, NamesIds, RequestNumber};
use verbatim_model::request::FollowGroup;

use crate::event::Programs;
use crate::node::AnswerPrograms;
use crate::platform::Transit;

/// What a later step may name of a step.
#[derive(Clone, Debug, Default)]
pub(crate) struct Found {
    pub(crate) nodes: Vec<Id>,
    pub(crate) points: Vec<(PointOf, Id)>,
    /// Whether a test of it holds.
    pub(crate) holds: bool,
}

/// An element an outpost follows, with its nearest window as the worker
/// read it when it opened the follow. A follow hears only its element's own
/// events (`TreeScope_Element`), so its callbacks judge each by this window
/// and make no call into the application to find it.
#[derive(Debug)]
pub struct FollowedElement<E> {
    /// The element.
    pub element: Transit<E>,
    /// Its nearest window.
    pub window: WindowHandle,
}

/// What a follow found to register on.
#[derive(Debug)]
pub struct Opened<E> {
    /// The elements to register on, none for one whose events another
    /// reader hears.
    pub elements: Vec<FollowedElement<E>>,
    /// Its group.
    pub group: FollowGroup,
}

/// A batch with what it has answered so far.
#[derive(Debug)]
pub struct Run<E> {
    /// Its request.
    pub number: RequestNumber,
    pub(crate) batch: Arc<Batch>,
    /// What its steps name.
    ids: Vec<Id>,
    /// How long Core awaits it: a step that acts does not run later.
    pub(crate) due: Bound,
    /// Each step answered so far, in order, with what it found.
    answered: Vec<(StepOutcome, Found)>,
    /// Every object kept for it. As it finishes, those its outcomes name are
    /// Core's, and the others are released ([`Self::unnamed`]).
    pub(crate) kept: Vec<Id>,
    /// What it found, if it opens a follow.
    pub opened: Option<Opened<E>>,
    /// The owners of the windows its outcomes name, read only by the
    /// listener, which alone tells Core of programs.
    pub(crate) owners: Owners,
    /// The programs it has read, so that it reads each process once: its own
    /// scratch, dropped with it.
    pub(crate) reads: AnswerPrograms,
}

/// Whether a run reads the owners of the windows its outcomes name.
#[derive(Debug)]
pub(crate) enum Owners {
    /// It does, into these.
    Read(Programs),
    /// It does not: an outpost's, which tells Core of no program.
    Unread,
}

impl<E> Run<E> {
    /// A batch with every step still to run.
    #[must_use]
    pub fn new(number: RequestNumber, due: Bound, mut batch: Batch) -> Self {
        let mut ids = Vec::new();
        batch.names_ids(&mut |named| ids.push(named.id()));
        Self {
            number,
            batch: Arc::new(batch),
            ids,
            due,
            answered: Vec::new(),
            kept: Vec::new(),
            opened: None,
            owners: Owners::Unread,
            reads: AnswerPrograms::default(),
        }
    }

    /// The same, reading the owners of the windows its outcomes name: the
    /// listener's, which tells Core of each before the answer that names it.
    #[must_use]
    pub fn reading_owners(number: RequestNumber, due: Bound, batch: Batch) -> Self {
        Self {
            owners: Owners::Read(Programs::new()),
            ..Self::new(number, due, batch)
        }
    }

    /// Takes the processes the windows its outcomes name have as their
    /// owners, which its root knows before it is answered; none for a run
    /// that reads none.
    pub fn take_programs(&mut self) -> Programs {
        match &mut self.owners {
            Owners::Read(programs) => std::mem::take(programs),
            Owners::Unread => Programs::new(),
        }
    }

    /// Whether its walks stop at a window read through MSAA: the listener's
    /// do, the run that reads owners, since an outpost completes the walk
    /// (ADR 0003, "A UI Automation focus read").
    pub(crate) const fn stops_at_msaa(&self) -> bool {
        matches!(self.owners, Owners::Read(_))
    }

    /// What it follows, if it opens a follow.
    #[must_use]
    pub fn watch(&self) -> Option<&Followed> {
        self.batch.watch()
    }

    /// The ids its steps name.
    #[must_use]
    pub fn ids(&self) -> &[Id] {
        &self.ids
    }

    /// Its next step, `None` once every one has an outcome.
    #[must_use]
    pub fn next(&self) -> Option<&Op> {
        let step = self.batch.steps().get(self.answered.len())?;
        Some(&step.op)
    }

    /// Whether a step has an outcome.
    #[must_use]
    pub const fn has_begun(&self) -> bool {
        !self.answered.is_empty()
    }

    /// How an earlier step holds for a later one: what is not there does not,
    /// and `None` when nothing is known, since it was refused, failed or was
    /// skipped.
    pub(crate) fn holds(&self, on: StepPlace) -> Option<bool> {
        let (outcome, found) = self.answered.get(usize::from(on.0))?;
        match outcome {
            StepOutcome::Done(_) => Some(found.holds),
            StepOutcome::NotThere(_) => Some(false),
            StepOutcome::Refused(_) | StepOutcome::Failed | StepOutcome::Skipped => None,
        }
    }

    /// The outcome its condition gives the next step without a run, for the
    /// steps a root answers.
    #[must_use]
    pub fn unrun(&self) -> Option<StepOutcome> {
        let when = self.batch.steps().get(self.place())?.when.as_ref()?;
        match &when.test {
            Holds::Step { on, .. } => {
                let runs = self.holds(*on).is_some_and(|holds| holds != when.negated);
                (!runs).then_some(StepOutcome::Skipped)
            }
            // Such a step has no text to compare points in.
            Holds::NotAfter { .. } => Some(StepOutcome::Refused(StepRefusal::Unsupported)),
        }
    }

    /// The place of its next step.
    #[must_use]
    pub const fn place(&self) -> usize {
        self.answered.len()
    }

    /// Gives the next step its outcome.
    pub fn answer(&mut self, outcome: StepOutcome) {
        self.answer_with(outcome, Found::default());
    }

    pub(crate) fn answer_with(&mut self, outcome: StepOutcome, found: Found) {
        self.answered.push((outcome, found));
    }

    /// Fails every step still to run.
    pub fn fail_rest(&mut self) {
        while self.next().is_some() {
            self.answer(StepOutcome::Failed);
        }
    }

    /// What the step at `of` found, `None` unless it was done.
    pub(crate) fn found(&self, of: StepPlace) -> Option<&Found> {
        match self.answered.get(usize::from(of.0))? {
            (StepOutcome::Done(_), found) => Some(found),
            _ => None,
        }
    }

    /// Takes the objects kept for it that no outcome names, for the worker
    /// that has them to release.
    pub(crate) fn unnamed(&mut self) -> Vec<Id> {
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
    pub fn leavings(self) -> (Vec<Id>, Vec<Transit<E>>) {
        let follows = self.opened.into_iter().flat_map(|opened| opened.elements);
        (
            self.kept,
            follows.map(|followed| followed.element).collect(),
        )
    }

    /// What it answers.
    #[must_use]
    pub fn finish(self) -> Vec<StepOutcome> {
        let answered = self.answered.into_iter();
        answered.map(|(outcome, _)| outcome).collect()
    }
}
