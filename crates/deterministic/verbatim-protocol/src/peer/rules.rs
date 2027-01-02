//! What a batch must hold to travel: each step's counts within their
//! bounds, and each answer a step names one that an earlier step gives. A
//! walk's bounds are its types' own ([`super::walk`]).

use super::batch::{Check, Gives, Op, OpKind, Part, Point, StepPlace};
use super::condition::{Holds, StepHolds, When};
use super::subject::Named;

impl Op {
    /// Whether it is a walk that may cross into another window, and so is
    /// sent Core's standing verdicts.
    pub(super) fn crosses(&self) -> bool {
        match self.part() {
            Part::PathFrom(_) | Part::Ancestors(_) | Part::Subtree(_) | Part::Resume(_) => true,
            Part::Read(_)
            | Part::Test(_)
            | Part::IsOneOf(_)
            | Part::Activate(_)
            | Part::TakeFocus(_)
            | Part::Text(_)
            | Part::UiaControllerFor(_) => false,
        }
    }

    /// What its subject names, `None` for a step that names no object.
    #[must_use]
    pub fn subject(&self) -> Option<Named<'_>> {
        Some(match self.part() {
            Part::Read(step) => step.subject.named(),
            Part::Test(step) => step.subject.named(),
            Part::IsOneOf(step) => step.subject.named(),
            Part::Activate(step) => step.subject.named(),
            Part::TakeFocus(step) => step.subject.named(),
            Part::Text(step) => return Some(step.subject()),
            Part::PathFrom(walk) => walk.start(),
            Part::UiaControllerFor(walk) => walk.start.named(),
            Part::Ancestors(walk) => walk.start(),
            Part::Subtree(walk) => walk.start(),
            Part::Resume(_) => return None,
        })
    }
}

impl Op {
    /// Whether each answer it names is one a step of `earlier` gives.
    pub(super) fn names_earlier(&self, earlier: &[Self]) -> bool {
        let kind = |place: StepPlace| earlier.get(usize::from(place.0)).map(Self::kind);
        let answers =
            |holds: &StepHolds| kind(holds.on).is_some_and(|kind| kind.answers(holds.check));
        let mut points = self.points();
        let mut holds = match self.when() {
            When::Always => true,
            When::Step(when) => answers(&when.test),
            When::Text(when) => match &when.test {
                Holds::Step(holds) => answers(holds),
                Holds::NotAfter { point, than } => {
                    points.extend([point, than]);
                    true
                }
            },
        };
        if let Some(Named::Earlier { place, .. }) = self.subject() {
            holds &= kind(place).is_some_and(OpKind::gives_nodes);
        }
        holds &= self
            .needs()
            .into_iter()
            .all(|(place, needed)| kind(place) == Some(needed));
        holds
            && points.into_iter().all(|point| match point {
                Point::Of(place, of) => kind(*place).is_some_and(|kind| of.answered_by(kind)),
                Point::Start | Point::End | Point::Held { .. } | Point::Baseline { .. } => true,
            })
    }
}

impl OpKind {
    /// Whether a step of this kind answers nodes.
    const fn gives_nodes(self) -> bool {
        matches!(self.gives(), Gives::Nodes)
    }

    /// Whether a step of this kind answers `check`. Each kind answers at most one, by
    /// which a reader knows what a condition tests from the step that it names: a test
    /// gives the node it tested whether or not it matched, so it answers no `Found`.
    const fn answers(self, check: Check) -> bool {
        match check {
            Check::Matched => matches!(self, Self::Test),
            Check::Found => !matches!(self, Self::Test) && !matches!(self.gives(), Gives::Nothing),
        }
    }
}
