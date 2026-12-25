//! What a batch must hold to travel: each step's counts within their
//! bounds, and each answer a step names one that an earlier step gives. A
//! walk's bounds are its types' own ([`super::walk`]).

use super::batch::{Before, Check, Op, OpKind, Point, Through};
use super::batch::{MAX_FIND_CALLS, MAX_FIND_MATCHES, MAX_UNITS, MAX_WHOLE_UNITS, StepPlace};
use super::condition::{BatchStep, Holds, StepHolds, When};
use super::subject::Named;
use super::walk::{Resume, Subtree};

impl Op {
    /// Whether its counts, depths and times are within their bounds.
    pub(super) fn within_bounds(&self) -> bool {
        match self {
            Self::ReadText(step) => {
                let most = if step.whole {
                    MAX_WHOLE_UNITS
                } else {
                    MAX_UNITS
                };
                (1..=most).contains(&step.count)
            }
            Self::ReadTextWithFormatting(step) => (1..=MAX_UNITS).contains(&step.count),
            Self::FindText(step) => {
                step.read >= 1
                    && step.limit.get() <= MAX_FIND_MATCHES
                    && step.calls.get() <= MAX_FIND_CALLS
            }
            Self::Read(_)
            | Self::Test(_)
            | Self::IsOneOf(_)
            | Self::Activate(_)
            | Self::TakeFocus(_)
            | Self::Caret(_)
            | Self::ReadRange(_)
            | Self::CompareSelection(_)
            | Self::Select(_)
            | Self::Locate(_)
            | Self::MoveBySentence(_)
            | Self::Visible(_)
            | Self::Move(_)
            | Self::ReadColours(_)
            | Self::ComparePoints(_)
            | Self::PathFrom(_)
            | Self::UiaControllerFor(_)
            | Self::Ancestors(_)
            | Self::Subtree(_)
            | Self::Resume(_) => true,
        }
    }

    /// Whether it is a walk that may cross into another window, and so is
    /// sent Core's standing verdicts.
    pub(super) fn crosses(&self) -> bool {
        match self {
            Self::PathFrom(_) | Self::Ancestors(_) => true,
            Self::Subtree(walk) => matches!(
                **walk,
                BatchStep {
                    step: Subtree::Raw { .. },
                    ..
                }
            ),
            Self::Resume(walk) => matches!(
                **walk,
                BatchStep {
                    step: Resume::Tree(_),
                    ..
                }
            ),
            Self::Read(_)
            | Self::Test(_)
            | Self::IsOneOf(_)
            | Self::Activate(_)
            | Self::TakeFocus(_)
            | Self::Caret(_)
            | Self::ReadText(_)
            | Self::ReadTextWithFormatting(_)
            | Self::ReadRange(_)
            | Self::CompareSelection(_)
            | Self::Select(_)
            | Self::Locate(_)
            | Self::MoveBySentence(_)
            | Self::Visible(_)
            | Self::Move(_)
            | Self::FindText(_)
            | Self::ReadColours(_)
            | Self::ComparePoints(_)
            | Self::UiaControllerFor(_) => false,
        }
    }

    /// What its subject names, `None` for a step that names no object.
    #[must_use]
    pub fn subject(&self) -> Option<Named<'_>> {
        Some(match self {
            Self::Read(step) => step.subject.named(),
            Self::Test(step) => step.subject.named(),
            Self::IsOneOf(step) => step.subject.named(),
            Self::Activate(step) => step.subject.named(),
            Self::TakeFocus(step) => step.subject.named(),
            Self::Caret(step) => step.subject.named(),
            Self::ReadText(step) => step.subject.named(),
            Self::ReadTextWithFormatting(step) => step.subject.named(),
            Self::ReadRange(step) => step.subject.named(),
            Self::CompareSelection(step) => step.subject.named(),
            Self::Select(step) => step.subject.named(),
            Self::Locate(step) => step.subject.named(),
            Self::MoveBySentence(step) => step.subject.named(),
            Self::Visible(step) => step.subject.named(),
            Self::Move(step) => step.subject.named(),
            Self::FindText(step) => step.subject.named(),
            Self::ReadColours(step) => step.subject.named(),
            Self::ComparePoints(step) => step.subject.named(),
            Self::PathFrom(walk) => walk.start(),
            Self::UiaControllerFor(walk) => walk.start.named(),
            Self::Ancestors(walk) => walk.start(),
            Self::Subtree(walk) => walk.start(),
            Self::Resume(_) => return None,
        })
    }

    /// The points it names.
    fn points(&self) -> Vec<&Point> {
        fn range<'a>(
            start: &'a Point,
            end: &'a Point,
            past: Option<&'a Through>,
        ) -> Vec<&'a Point> {
            let mut points = vec![start, end];
            points.extend(past.into_iter().flat_map(|past| [&past.start, &past.end]));
            points
        }
        match self {
            Self::ReadText(step) => vec![&step.at],
            Self::ReadTextWithFormatting(step) => vec![&step.at],
            Self::Locate(step) => vec![&step.at],
            Self::Move(step) => vec![&step.at],
            Self::FindText(step) => vec![&step.at],
            Self::ReadRange(step) => range(&step.start, &step.end, step.through.as_ref()),
            Self::Select(step) => range(&step.start, &step.end, step.through.as_ref()),
            Self::ComparePoints(step) => vec![&step.point, &step.than],
            Self::Read(_)
            | Self::Test(_)
            | Self::IsOneOf(_)
            | Self::Activate(_)
            | Self::TakeFocus(_)
            | Self::Caret(_)
            | Self::CompareSelection(_)
            | Self::MoveBySentence(_)
            | Self::Visible(_)
            | Self::ReadColours(_)
            | Self::PathFrom(_)
            | Self::UiaControllerFor(_)
            | Self::Ancestors(_)
            | Self::Subtree(_)
            | Self::Resume(_) => Vec::new(),
        }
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
        match self {
            Op::ReadColours(step) => {
                holds &= kind(step.screen) == Some(OpKind::Visible)
                    && kind(step.top) == Some(OpKind::ReadText);
            }
            Op::CompareSelection(step) => {
                holds &= kind(step.after) == Some(OpKind::Caret);
                if let Before::SelectionOf(place) = step.before {
                    holds &= kind(place) == Some(OpKind::Caret);
                }
            }
            Op::Read(_)
            | Op::Test(_)
            | Op::IsOneOf(_)
            | Op::Activate(_)
            | Op::TakeFocus(_)
            | Op::Caret(_)
            | Op::ReadText(_)
            | Op::ReadTextWithFormatting(_)
            | Op::ReadRange(_)
            | Op::Select(_)
            | Op::Locate(_)
            | Op::MoveBySentence(_)
            | Op::Visible(_)
            | Op::Move(_)
            | Op::FindText(_)
            | Op::ComparePoints(_)
            | Op::PathFrom(_)
            | Op::UiaControllerFor(_)
            | Op::Ancestors(_)
            | Op::Subtree(_)
            | Op::Resume(_) => {}
        }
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
        matches!(
            self,
            Self::Read
                | Self::Test
                | Self::PathFrom
                | Self::UiaControllerFor
                | Self::Ancestors
                | Self::Subtree
                | Self::Resume
        )
    }

    /// Whether a step of this kind answers `check`.
    const fn answers(self, check: Check) -> bool {
        match check {
            Check::Matched => matches!(self, Self::Test),
            Check::Found => {
                self.gives_nodes() || matches!(self, Self::IsOneOf | Self::Caret | Self::Move)
            }
        }
    }
}
