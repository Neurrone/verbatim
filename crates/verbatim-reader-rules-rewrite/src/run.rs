//! A batch on its way through a reader: its steps in order, what each has
//! answered, and the objects it brings. The root holds it between jobs and
//! a worker while one runs.

use std::sync::Arc;

use verbatim_model::peer::batch::{Batch, Holds, Op, PointOf, StepOutcome, StepPlace, StepRefusal};
use verbatim_model::peer::{Bound, IdPlace, IdRef, RequestNumber};
use verbatim_model::request::FollowGroup;

use crate::arena::{Key, Made, Named, Names};
use crate::platform::Transit;

/// What a later step may name of a step.
#[derive(Clone, Debug, Default)]
pub(crate) struct Found {
    pub(crate) nodes: Vec<Key>,
    pub(crate) points: Vec<(PointOf, Key)>,
    /// Whether a test of it holds.
    pub(crate) holds: bool,
}

/// A follow a batch opened, whose registration is still to be made.
#[derive(Debug)]
pub struct Opened<E> {
    /// Its number.
    pub number: RequestNumber,
    /// The node it follows.
    pub node: Made,
    /// The elements to register on, none for one whose events another
    /// reader hears.
    pub elements: Vec<Transit<E>>,
    /// Its group.
    pub group: FollowGroup,
}

/// A batch with what it has answered so far.
#[derive(Debug)]
pub struct Run<E> {
    /// Its request.
    pub number: RequestNumber,
    pub(crate) batch: Arc<Batch>,
    /// The ids it names, as its root found them when its job was given.
    pub names: Names<E>,
    /// How long Core awaits it: a step that acts does not run later.
    pub(crate) due: Bound,
    outcomes: Vec<StepOutcome>,
    pub(crate) found: Vec<Found>,
    pub(crate) made: Vec<Made>,
    /// Objects kept for a later step alone.
    pub(crate) spare: Vec<Key>,
    /// The follows opened since the root last took them.
    pub opened: Vec<Opened<E>>,
}

impl<E> Run<E> {
    /// A batch with every step still to run.
    #[must_use]
    pub fn new(number: RequestNumber, due: Bound, batch: Batch) -> Self {
        Self {
            number,
            batch: Arc::new(batch),
            names: Names::new(),
            due,
            outcomes: Vec::new(),
            found: Vec::new(),
            made: Vec::new(),
            spare: Vec::new(),
            opened: Vec::new(),
        }
    }

    /// The batch.
    #[must_use]
    pub fn batch(&self) -> &Batch {
        &self.batch
    }

    /// Its next step, `None` once every one has an outcome.
    #[must_use]
    pub fn next(&self) -> Option<&Op> {
        let step = self.batch.steps().get(self.outcomes.len())?;
        Some(&step.op)
    }

    /// Whether a step has an outcome.
    #[must_use]
    pub const fn has_begun(&self) -> bool {
        !self.outcomes.is_empty()
    }

    /// How an earlier step holds for a later one, `None` when it was
    /// skipped.
    pub(crate) fn holds(&self, on: StepPlace) -> Option<bool> {
        match self.outcome(on) {
            Some(StepOutcome::Skipped) => None,
            Some(StepOutcome::Done(_)) => {
                let found = self.found.get(usize::from(on.0));
                Some(found.is_some_and(|found| found.holds))
            }
            _ => Some(false),
        }
    }

    /// The outcome its condition gives the next step without a run, for the
    /// steps a root answers.
    #[must_use]
    pub fn unrun(&self) -> Option<StepOutcome> {
        let when = self.batch.steps().get(self.place())?.when.as_ref()?;
        match when.test {
            Holds::Step { on, .. } => {
                let runs = self.holds(on).is_some_and(|holds| holds != when.negated);
                (!runs).then_some(StepOutcome::Skipped)
            }
            // Such a step has no text to compare points in.
            Holds::NotAfter { .. } => Some(StepOutcome::Refused(StepRefusal::Unsupported)),
        }
    }

    pub(crate) fn place(&self) -> usize {
        self.outcomes.len()
    }

    /// Gives the next step its outcome.
    pub fn answer(&mut self, outcome: StepOutcome) {
        self.answer_with(outcome, Found::default());
    }

    pub(crate) fn answer_with(&mut self, outcome: StepOutcome, found: Found) {
        self.outcomes.push(outcome);
        self.found.push(found);
    }

    /// Skips every step still to run.
    pub fn skip_rest(&mut self) {
        while self.next().is_some() {
            self.answer(StepOutcome::Skipped);
        }
    }

    pub(crate) fn outcome(&self, of: StepPlace) -> Option<&StepOutcome> {
        self.outcomes.get(usize::from(of.0))
    }

    /// Adds an object to the table the answer brings, and names it. `None`
    /// when the table is full, which a batch's bounds leave no room for.
    pub(crate) fn bring<K>(&mut self, made: Made) -> Option<IdRef<K>> {
        let at = u16::try_from(self.made.len()).ok()?;
        self.made.push(made);
        Some(IdRef::at(IdPlace {
            of: self.number.0,
            at,
        }))
    }

    /// Everything it holds, to release when its answer is not to be sent.
    #[must_use]
    pub fn leavings(self) -> (Vec<Key>, Vec<Transit<E>>) {
        let opened = self.opened.iter().map(|opened| opened.node.key);
        let made = self.made.iter().map(|made| made.key);
        let keys = made.chain(opened).chain(self.spare).collect();
        let lent = self.names.into_values().filter_map(|name| match name {
            Named::Kept(_) => None,
            Named::Lent(lent) => Some(lent.element),
        });
        let follows = self.opened.into_iter().flat_map(|opened| opened.elements);
        (keys, lent.chain(follows).collect())
    }

    /// What it answers: the objects in its table's order, and each step's
    /// outcome.
    #[must_use]
    pub fn finish(self) -> (Vec<Made>, Vec<StepOutcome>) {
        (self.made, self.outcomes)
    }
}
