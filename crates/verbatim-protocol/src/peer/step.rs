//! The typed steps a job writes into a [`Plan`](super::plan::Plan), each
//! with its answer's type. Most are the steps as they travel; those that
//! read properties are generic over the set they read
//! (ADR 0007, "The rewrite", "How Core asks the readers").

use std::marker::PhantomData;

use super::batch::{
    self, BatchStep, CaretAt, Chunks, Conditioned, Done, Guard, Malformed, Moved, Op, Order,
    SentenceMoved, VisibleText,
};
use super::identity::Identity;
use super::program::NodeWindow;
use super::properties::{NodeApi, ReadSet};
use super::read::{PropertyRead, PropertyReads, answers_in_order};
use super::reference::{FormattedTextNodeRef, Holding, IntoCore as _, NodeRef, ReaderNodeRef};
use super::set::PropertySet;
use super::subject::{Can, Slot};
use super::walk_answers::{ReaderNodeAnswer, Tested};
use verbatim_model::property::PropertyId;
use verbatim_model::{ActionName, FormatSet, TextUnit};

pub use super::batch::{
    Activate, Caret, ComparePoints, CompareSelection, FindText, IsOneOf, Locate, Move,
    MoveBySentence, ReadColours, ReadRange, ReadText, Select, TakeFocus, Test, Visible,
};
pub use super::fields::{
    ControlStart, EndEdge, Fields, FormattedChunks, Inner, Piece, StartEdge, TextRun,
};
pub use super::walk_steps::{
    Ancestors, Branch, CrossingWalkAnswer, Heard, NodePlace, PathAnswer, PathFrom, PathPlace,
    PausedRef, PausedTreeRef, PausedUiaTreeRef, ResumeTree, ResumeUiaTree, Subtree, TreeAnswer,
    TreeEnd, UiaControllerFor, UiaSubtree, UiaTreeAnswer,
};

/// Keeps [`Step`] and [`Asks`](super::plan::Asks) to the types declared here.
pub(super) mod sealed {
    /// What only those types are.
    pub trait Sealed {}
}

/// A step that ends with its batch: every step but
/// [`Follow`](batch::Follow).
/// Only this module's steps are, so a feature cannot write one of its own that
/// opens the desktop's watch:
///
/// ```compile_fail
/// use verbatim_protocol::peer::Holding;
/// use verbatim_protocol::peer::batch::{Done, Malformed, Op};
/// use verbatim_protocol::peer::step::Step;
///
/// struct Mine(Op);
///
/// impl Step for Mine {
///     type Answer = ();
///     type Condition = crate::peer::batch::Condition;
///
///     fn op(self, _when: Option<Self::Condition>) -> Op {
///         self.0
///     }
///
///     fn parse(_done: Done, _places: usize, _by: &mut Holding<'_>) -> Result<(), Malformed> {
///         Ok(())
///     }
/// }
/// ```
pub trait Step: Sized + sealed::Sealed {
    /// What it answers.
    type Answer: Send + 'static;

    /// The condition its kind takes.
    type Condition: Guard;

    /// The step as it travels, run when `when` holds.
    fn op(self, when: Option<Self::Condition>) -> Op;

    /// How many places its answer may name of what it asks, which the parse
    /// checks each against: its plan keeps this count, since
    /// [`op`](Self::op) uses the step up.
    fn places(&self) -> usize {
        0
    }

    /// Its answer, parsed once, its references held by `by`, to a step whose
    /// [`places`](Self::places) were `places`.
    ///
    /// # Errors
    ///
    /// [`Malformed`] when `done` is not an answer to it.
    fn parse(done: Done, places: usize, by: &mut Holding<'_>) -> Result<Self::Answer, Malformed>;

    /// Its answer when its condition does not hold; `None` for a step with
    /// no condition.
    #[must_use]
    fn skipped() -> Option<Self::Answer> {
        None
    }
}

/// A step whose answer holds nodes, references of type `Node`, which a
/// later step can name as its subject ([`Plan::earlier`](super::Plan::earlier)).
pub trait GivesNodes: Step {
    /// The type of reference its nodes are.
    type Node;
}

/// A step with a condition: it answers `None` when that does not hold.
#[derive(Debug)]
pub struct If<S>(pub(super) S);

impl<S> sealed::Sealed for If<S> {}

impl<S: GivesNodes> GivesNodes for If<S> {
    type Node = S::Node;
}

impl GivesNodes for Test {
    type Node = NodeRef;
}

impl<S: PropertySet> GivesNodes for Read<S> {
    type Node = NodeRef;
}

impl<S: PropertySet> GivesNodes for ReadNode<S> {
    type Node = NodeRef;
}

impl<S: Step> Step for If<S> {
    type Answer = Option<S::Answer>;
    type Condition = S::Condition;

    fn op(self, when: Option<Self::Condition>) -> Op {
        self.0.op(when)
    }

    fn places(&self) -> usize {
        self.0.places()
    }

    fn parse(
        done: Done,
        places: usize,
        by: &mut Holding<'_>,
    ) -> Result<Option<S::Answer>, Malformed> {
        S::parse(done, places, by).map(Some)
    }

    fn skipped() -> Option<Option<S::Answer>> {
        Some(None)
    }
}

/// Implements [`Step`] for the steps that travel as they are written: those
/// in `as_is`, whose answer Core takes as it comes, and those in `turned`,
/// whose answer's references Core then holds.
macro_rules! plain {
    (
        as_is { $($step:ident => $answer:ty,)+ }
        turned { $($turned:ident => $core:ty,)+ }
    ) => {
        $( plain!(@step $step => $answer, |answer, _by| answer); )+
        $( plain!(@step $turned => $core, |answer, by| answer.into_core(by)); )+
    };
    (@step $step:ident => $answer:ty, |$done:ident, $by:ident| $take:expr) => {
        impl sealed::Sealed for $step {}

        impl Step for $step {
            type Answer = $answer;
            type Condition = <$step as Conditioned>::Condition;

            fn op(self, when: Option<Self::Condition>) -> Op {
                BatchStep { step: self, when }.into()
            }

            fn parse(
                done: Done,
                _places: usize,
                $by: &mut Holding<'_>,
            ) -> Result<$answer, Malformed> {
                match done {
                    Done::$step($done) => Ok($take),
                    _ => Err(Malformed::Kind),
                }
            }
        }
    };
}

plain! {
    as_is {
        IsOneOf => Option<u32>,
        Activate => Option<ActionName>,
        TakeFocus => (),
        ReadRange => batch::RangeText,
        CompareSelection => verbatim_model::SelectionDifference,
        Select => super::message::Time,
        Locate => batch::Located,
        FindText => Vec<batch::FoundText>,
        ReadColours => Vec<Vec<verbatim_model::TerminalColourRun>>,
        ComparePoints => Order,
    }
    turned {
        Test => Tested,
        Caret => CaretAt,
        ReadText => Chunks,
        MoveBySentence => SentenceMoved,
        Visible => VisibleText,
        Move => Moved,
    }
}

/// The object whose properties the set `S` reads.
#[derive(Debug)]
pub struct Read<S> {
    subject: batch::Subject<NodeRef>,
    set: PhantomData<fn() -> S>,
}

impl<S> Read<S> {
    /// Reads `subject`.
    #[must_use]
    pub fn of(subject: impl Into<batch::Subject<NodeRef>>) -> Self {
        Self {
            subject: subject.into(),
            set: PhantomData,
        }
    }

    /// Answers the node too, for a subject Core has no reference to yet.
    #[must_use]
    pub const fn with_node(self) -> ReadNode<S> {
        ReadNode(self)
    }
}

impl<S> sealed::Sealed for Read<S> {}

impl<S: PropertySet> Step for Read<S> {
    type Answer = S;
    type Condition = <batch::Read as Conditioned>::Condition;

    fn op(self, when: Option<Self::Condition>) -> Op {
        let step = batch::Read {
            subject: self.subject,
            set: asked::<S>(),
        };
        BatchStep { step, when }.into()
    }

    fn parse(done: Done, places: usize, by: &mut Holding<'_>) -> Result<S, Malformed> {
        ReadNode::<S>::parse(done, places, by).map(|found| found.read)
    }
}

/// A [`Read`] that answers its node with the properties.
#[derive(Debug)]
pub struct ReadNode<S>(Read<S>);

impl<S> sealed::Sealed for ReadNode<S> {}

impl<S: PropertySet> Step for ReadNode<S> {
    type Answer = Found<S>;
    type Condition = <Read<S> as Step>::Condition;

    fn op(self, when: Option<Self::Condition>) -> Op {
        self.0.op(when)
    }

    fn parse(done: Done, _places: usize, by: &mut Holding<'_>) -> Result<Found<S>, Malformed> {
        let Done::Read(read) = done else {
            return Err(Malformed::Kind);
        };
        Found::parse(read, by)
    }
}

/// Units of text with the controls they are in, each read as the set `S`, and
/// their formatting: NVDA's `getTextWithFields` (`textInfos/__init__.py` 449).
/// It asks UI Automation alone, so its subject is an element.
#[derive(Debug)]
pub struct ReadTextWithFormatting<S> {
    /// The text's element.
    pub subject: batch::Subject<FormattedTextNodeRef>,
    /// Where it starts.
    pub at: batch::Point,
    /// The unit.
    pub unit: TextUnit,
    /// How many, 1 to [`MAX_UNITS`](batch::MAX_UNITS).
    pub count: u16,
    /// The formatting read, beside the language.
    pub formats: FormatSet,
    /// Whether the first chunk's character offset is answered.
    pub char_offset: bool,
    /// What is read of each control.
    pub set: PhantomData<fn() -> S>,
}

impl<S> sealed::Sealed for ReadTextWithFormatting<S> {}

impl<S: PropertySet> Step for ReadTextWithFormatting<S> {
    type Answer = FormattedChunks<S>;
    type Condition = <batch::ReadTextWithFormatting as Conditioned>::Condition;

    fn op(self, when: Option<Self::Condition>) -> Op {
        let step = batch::ReadTextWithFormatting {
            subject: self.subject,
            at: self.at,
            unit: self.unit,
            count: self.count,
            formats: self.formats,
            // The lists are chosen by the subject's API: a UI Automation
            // subject's request has the MSAA and IAccessible2 ones empty,
            // whatever the set names. Another API's subject brings lists of
            // its own and leaves these as they are, or every UI Automation
            // text's recorded request changes (Claude, 2026-12-25).
            controls: asked_of_uia::<S, _>(),
            char_offset: self.char_offset,
        };
        BatchStep { step, when }.into()
    }

    fn parse(
        done: Done,
        _places: usize,
        by: &mut Holding<'_>,
    ) -> Result<FormattedChunks<S>, Malformed> {
        let Done::ReadTextWithFormatting(read) = done else {
            return Err(Malformed::Kind);
        };
        read.parse(by)
    }
}

/// The properties asked of a node a step answers: the set's, then those of
/// its identity, each in the list of the APIs that read it.
pub(super) fn asked<S: PropertySet>() -> ReadSet<NodeRef> {
    ReadSet::<NodeRef>::of(&[S::PROPERTIES, identity_asked(S::PROPERTIES)].concat())
}

/// The properties of a node's identity asked beside `set`. A window asked its
/// provider alone is told by its address: an `IAccessible2` object's unique id
/// needs that object, whose fetch from another process takes longer than the
/// probe does.
fn identity_asked(set: &[PropertyId]) -> &'static [PropertyId] {
    if set == [PropertyId::UiaProvider] {
        &[PropertyId::RuntimeId, PropertyId::MsaaAddress]
    } else {
        &Identity::PROPERTIES
    }
}

/// The same of a step that answers only UI Automation elements.
pub(super) fn asked_of_uia<S: PropertySet, R: Slot<Uia = Can<true>>>() -> ReadSet<R> {
    ReadSet::of_an_element(&[S::PROPERTIES, &Identity::PROPERTIES].concat())
}

/// A node a step found, with the set it read.
#[derive(Debug)]
pub struct Found<S, N = NodeRef> {
    /// The node, its API alone in what the listener read of an event's
    /// element.
    pub node: N,
    /// Its nearest window.
    pub window: NodeWindow,
    /// Which object it is, `None` when nothing tells it from another.
    pub identity: Option<Identity>,
    /// Its properties.
    pub read: S,
}

impl<S: PropertySet, N: Slot> Found<S, N> {
    /// The node `read` answers, its properties those the set asks of a
    /// node of its API: one its API has no read for was not asked, and is
    /// none to the set. Core holds its node only once the rest is right.
    pub(super) fn parse(
        read: ReaderNodeAnswer<N>,
        by: &mut Holding<'_>,
    ) -> Result<Self, Malformed> {
        let ReaderNodeAnswer { node, mut values } = read;
        let of: ReaderNodeRef = node.clone().into();
        let identity = Identity::take(&of, &mut values)?;
        let window = of.window().ok_or(Malformed::Windowless)?;
        let api = NodeApi::of(&of);
        let asked = ReadSet::<NodeRef>::of(S::PROPERTIES).asked_of(api);
        let values = answers_in_order(&asked, values);
        let mut values: Vec<_> = values
            .map_err(|_mismatch| Malformed::Properties)?
            .into_iter()
            .map(Some)
            .collect();
        let mut answers = Vec::with_capacity(S::PROPERTIES.len());
        for &id in S::PROPERTIES {
            let value = match asked.iter().position(|each| *each == id) {
                Some(place) => values
                    .get_mut(place)
                    .and_then(Option::take)
                    .ok_or(Malformed::Properties)?,
                None => Ok(None),
            };
            answers.push(PropertyRead { id, value });
        }
        let set = S::parse(PropertyReads(answers)).map_err(|_mismatch| Malformed::Properties)?;
        Ok(Self {
            node: node.into_core(by),
            window,
            identity,
            read: set,
        })
    }
}

impl<S> Found<S> {
    /// What was read, with its node's API in place of the node.
    pub(super) fn without_node(self) -> Found<S, NodeApi> {
        Found {
            node: NodeApi::of_held(&self.node),
            window: self.window,
            identity: self.identity,
            read: self.read,
        }
    }
}
