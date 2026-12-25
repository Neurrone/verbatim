//! When a step of a batch runs: the conditions, which test what an earlier
//! step found or how two points of a text lie, and [`BatchStep`], a step with
//! the condition its kind takes.

use std::fmt;

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use verbatim_names_ids::NamesIds;

use super::batch::{Check, Op, Point, StepPlace};
use super::ids::{NamesIds, SeenRef, names_no_ids};

/// What an earlier step found, as a condition tests it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StepHolds {
    /// The step.
    pub on: StepPlace,
    /// What of it.
    pub check: Check,
}

/// What a [`TextCondition`] tests.
#[derive(Clone, Debug, Serialize, Deserialize, NamesIds)]
pub enum Holds {
    /// What an earlier step found.
    Step(StepHolds),
    /// Whether `point` lies at or before `than` in this step's text.
    NotAfter {
        /// The point.
        point: Point,
        /// The other.
        than: Point,
    },
}

/// What must hold, or when `negated` must not, for a step with no text to
/// run: only what an earlier step found, since it has no text to compare
/// points in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Condition {
    /// The test.
    pub test: StepHolds,
    /// Whether it must not hold.
    pub negated: bool,
}

/// What must hold, or when `negated` must not, for a text step to run:
/// what an earlier step found, or how two points of its text lie.
#[derive(Clone, Debug, Serialize, Deserialize, NamesIds)]
pub struct TextCondition {
    /// The test.
    pub test: Holds,
    /// Whether it must not hold.
    pub negated: bool,
}

impl From<Condition> for TextCondition {
    fn from(condition: Condition) -> Self {
        Self {
            test: Holds::Step(condition.test),
            negated: condition.negated,
        }
    }
}

/// When a step runs, as its kind's condition says.
#[derive(Clone, Copy, Debug)]
pub enum When<'a> {
    /// Whenever the steps it names are done.
    Always,
    /// A step with no text, under this condition.
    Step(&'a Condition),
    /// A text step, under this condition.
    Text(&'a TextCondition),
}

/// The kinds of condition: [`Condition`] and [`TextCondition`]. Only they
/// are.
pub trait Guard:
    Clone + fmt::Debug + Serialize + DeserializeOwned + NamesIds + guard::Sealed
{
    /// Whether it is [`TextCondition`], the one a step over a text takes.
    const OF_TEXT: bool;

    /// When a step under `when` runs.
    fn view(when: Option<&Self>) -> When<'_>;

    /// The earlier step it tests, `None` for one that compares points.
    fn tested(&self) -> Option<StepPlace>;
}

mod guard {
    /// What only the kinds of condition are.
    pub trait Sealed {}
}

impl guard::Sealed for Condition {}
impl guard::Sealed for TextCondition {}

impl Guard for Condition {
    const OF_TEXT: bool = false;

    fn view(when: Option<&Self>) -> When<'_> {
        when.map_or(When::Always, When::Step)
    }

    fn tested(&self) -> Option<StepPlace> {
        Some(self.test.on)
    }
}

impl Guard for TextCondition {
    const OF_TEXT: bool = true;

    fn view(when: Option<&Self>) -> When<'_> {
        when.map_or(When::Always, When::Text)
    }

    fn tested(&self) -> Option<StepPlace> {
        match &self.test {
            Holds::Step(holds) => Some(holds.on),
            Holds::NotAfter { .. } => None,
        }
    }
}

/// A step that travels, with the kind of condition it takes.
pub trait Conditioned: Sized {
    /// The condition it takes.
    type Condition: Guard;

    /// The operation of `step`.
    fn op(step: BatchStep<Self>) -> Op;
}

/// One step of a batch, with the condition its own kind takes, so that a
/// condition no step of its kind can run under cannot be written: a step
/// with no text compares no points,
///
/// ```compile_fail,E0308
/// use verbatim_protocol::peer::batch::{BatchStep, Holds, Point, Read, ReadSet, Subject, TextCondition};
/// use verbatim_protocol::peer::NodeRef;
///
/// fn read(node: &NodeRef) -> BatchStep<Read> {
///     let test = Holds::NotAfter { point: Point::Start, than: Point::End };
///     let when = TextCondition { test, negated: false };
///     let step = Read { subject: Subject::from(node), set: ReadSet::new() };
///     BatchStep { step, when: Some(when) }
/// }
/// ```
///
/// A text step compares points:
///
/// ```
/// use verbatim_protocol::peer::batch::{BatchStep, Holds, Point, Subject, TextCondition, Visible};
/// use verbatim_protocol::peer::TextNodeRef;
///
/// fn visible(node: &TextNodeRef) -> BatchStep<Visible> {
///     let test = Holds::NotAfter { point: Point::Start, than: Point::End };
///     let when = TextCondition { test, negated: false };
///     BatchStep { step: Visible { subject: Subject::from(node) }, when: Some(when) }
/// }
/// ```
///
/// A text step, or an act, takes no plain window, which has neither a text
/// nor an action:
///
/// ```compile_fail,E0277
/// use verbatim_protocol::peer::batch::{Subject, Visible};
/// use verbatim_protocol::peer::{CoreRef, PlainWindow};
/// use verbatim_model::WindowHandle;
///
/// fn visible(window: WindowHandle) -> Visible {
///     Visible { subject: Subject::<CoreRef<PlainWindow>>::plain(window).into() }
/// }
/// ```
///
/// ```compile_fail,E0277
/// use verbatim_protocol::peer::batch::{Activate, Subject};
/// use verbatim_protocol::peer::{CoreRef, PlainWindow};
/// use verbatim_model::WindowHandle;
///
/// fn activate(window: WindowHandle) -> Activate {
///     Activate { subject: Subject::<CoreRef<PlainWindow>>::plain(window).into() }
/// }
/// ```
///
/// ```compile_fail,E0277
/// use verbatim_protocol::peer::batch::{Subject, TakeFocus};
/// use verbatim_protocol::peer::{CoreRef, PlainWindow};
/// use verbatim_model::WindowHandle;
///
/// fn take_focus(window: WindowHandle) -> TakeFocus {
///     TakeFocus { subject: Subject::<CoreRef<PlainWindow>>::plain(window).into() }
/// }
/// ```
///
/// A UI Automation or MSAA window's own object is one, read through its
/// API:
///
/// ```
/// use verbatim_protocol::peer::batch::{Activate, Subject};
/// use verbatim_protocol::peer::MsaaNodeRef;
/// use verbatim_model::WindowHandle;
///
/// fn activate(window: WindowHandle) -> Activate {
///     Activate { subject: Subject::<MsaaNodeRef>::window(window).into() }
/// }
/// ```
#[derive(Debug, Serialize, Deserialize)]
#[serde(bound(serialize = "S: Serialize", deserialize = "S: Deserialize<'de>"))]
pub struct BatchStep<S: Conditioned> {
    /// The step.
    pub step: S,
    /// When it runs; `None` whenever the steps it names are done.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub when: Option<S::Condition>,
}

impl<S: Conditioned> BatchStep<S> {
    /// `step`, run whenever the steps it names are done.
    #[must_use]
    pub fn boxed(step: S) -> Box<Self> {
        Box::new(Self { step, when: None })
    }
}

impl<S: Conditioned> std::ops::Deref for BatchStep<S> {
    type Target = S;

    fn deref(&self) -> &S {
        &self.step
    }
}

impl<S: Conditioned> std::ops::DerefMut for BatchStep<S> {
    fn deref_mut(&mut self) -> &mut S {
        &mut self.step
    }
}

impl<S: Conditioned + NamesIds> NamesIds for BatchStep<S> {
    fn names_ids(&mut self, seen: &mut SeenRef<'_>) {
        self.step.names_ids(seen);
        self.when.names_ids(seen);
    }
}

impl<S: Conditioned> From<BatchStep<S>> for Op {
    fn from(step: BatchStep<S>) -> Self {
        S::op(step)
    }
}

names_no_ids!(Check, Condition, StepHolds);
