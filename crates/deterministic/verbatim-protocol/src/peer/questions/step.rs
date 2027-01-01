//! The typed steps a job writes into a [`Plan`](super::plan::Plan), each
//! with its answer's type. Most are the steps as they travel; those that
//! read properties are generic over the set they read
//! (ADR 0007, "The rewrite", "How Core asks the readers").

use std::marker::PhantomData;

use super::super::batch::{self, BatchStep, Conditioned, Done, Guard, Malformed, Op};
use super::super::identity::Identity;
use super::super::program::NodeWindow;
use super::super::properties::{NodeApi, ReadSet};
use super::super::reference::{
    FormattedTextNodeRef, Holding, IntoCore as _, MsaaNodeRef, NodeRef, ReaderNodeRef,
};
use super::super::subject::{Can, Slot};
use super::super::walk_answers::ReaderNodeAnswer;
use super::set::{PropertySet, ReadAs};
use verbatim_model::{FormatSet, TextUnit};

mod chosen;

pub use super::super::batch::written::*;
pub use super::super::fields::{
    ControlStart, EndEdge, Fields, FormattedChunks, Inner, Piece, StartEdge, TextRun,
};
pub use super::walk_steps::{
    Ancestors, Branch, CrossingWalkAnswer, Heard, NodePlace, PathAnswer, PathFrom, PathPlace,
    PausedTreeRef, ResumeTree, Subtree, TreeAnswer, TreeEnd, UiaControllerFor,
};
pub use chosen::Chosen;

/// Keeps [`Step`] and [`Asks`](super::plan::Asks) to the types declared here.
pub(in crate::peer) mod sealed {
    /// What only those types are.
    pub trait Sealed {}
}

/// A step that ends with its batch: every step but
/// [`Follow`](batch::Follow).
/// Only this module's steps are, so a feature cannot write one of its own that
/// opens the desktop's watch.
pub trait Step: Sized + sealed::Sealed {
    /// What it answers.
    type Answer: Send + 'static;

    /// The condition its kind takes.
    type Condition: Guard;

    /// What of the step its answer is parsed by.
    type Kept: Send + 'static;

    /// What its plan keeps to parse its answer by, since [`op`](Self::op) uses
    /// the step up.
    fn kept(&self) -> Self::Kept;

    /// The step as it travels, run when `when` holds.
    fn op(self, when: Option<Self::Condition>) -> Op;

    /// Its answer, parsed once, its references held by `by`, to the step that
    /// `kept` is of.
    ///
    /// # Errors
    ///
    /// [`Malformed`] when `done` is not an answer to it.
    fn parse(done: Done, kept: Self::Kept, by: &mut Holding<'_>)
    -> Result<Self::Answer, Malformed>;

    /// Its answer when its condition does not hold; `None` for a step with
    /// no condition.
    #[must_use]
    fn skipped() -> Option<Self::Answer> {
        None
    }
}

/// A step whose answer holds nodes, references of type `Node`, which a
/// later step can name as its subject ([`Plan::earlier`](super::super::Plan::earlier)).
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

impl<S: ReadAs> GivesNodes for Read<S> {
    type Node = NodeRef;
}

impl<S: ReadAs> GivesNodes for ReadNode<S> {
    type Node = NodeRef;
}

impl<S: Step> Step for If<S> {
    type Answer = Option<S::Answer>;
    type Condition = S::Condition;
    type Kept = S::Kept;

    fn kept(&self) -> S::Kept {
        self.0.kept()
    }

    fn op(self, when: Option<Self::Condition>) -> Op {
        self.0.op(when)
    }

    fn parse(
        done: Done,
        kept: S::Kept,
        by: &mut Holding<'_>,
    ) -> Result<Option<S::Answer>, Malformed> {
        S::parse(done, kept, by).map(Some)
    }

    fn skipped() -> Option<Option<S::Answer>> {
        Some(None)
    }
}

/// The object whose properties the set `S` reads.
#[derive(Debug)]
pub struct Read<S: ReadAs> {
    subject: batch::Subject<NodeRef>,
    set: S::Asked,
}

impl<S: PropertySet> Read<S> {
    /// Reads `subject`.
    #[must_use]
    pub fn of(subject: impl Into<batch::Subject<NodeRef>>) -> Self {
        Self {
            subject: subject.into(),
            set: PhantomData,
        }
    }
}

impl<S: ReadAs> Read<S> {
    /// Answers the node too, for a subject Core has no reference to yet.
    #[must_use]
    pub fn with_node(self) -> ReadNode<S> {
        ReadNode(self)
    }
}

impl<S: ReadAs> sealed::Sealed for Read<S> {}

impl<S: ReadAs> Step for Read<S> {
    type Answer = S;
    type Condition = <batch::Read as Conditioned>::Condition;
    type Kept = S::Asked;

    fn kept(&self) -> S::Asked {
        self.set.clone()
    }

    fn op(self, when: Option<Self::Condition>) -> Op {
        let step = batch::Read {
            set: asked::<S>(&self.set),
            subject: self.subject,
        };
        BatchStep { step, when }.into()
    }

    fn parse(done: Done, set: S::Asked, by: &mut Holding<'_>) -> Result<S, Malformed> {
        ReadNode::<S>::parse(done, set, by).map(|found| found.read)
    }
}

/// A [`Read`] that answers its node with the properties.
#[derive(Debug)]
pub struct ReadNode<S: ReadAs>(Read<S>);

impl<S: ReadAs> sealed::Sealed for ReadNode<S> {}

impl<S: ReadAs> Step for ReadNode<S> {
    type Answer = Found<S>;
    type Condition = <Read<S> as Step>::Condition;
    type Kept = S::Asked;

    fn kept(&self) -> S::Asked {
        self.0.kept()
    }

    fn op(self, when: Option<Self::Condition>) -> Op {
        self.0.op(when)
    }

    fn parse(done: Done, set: S::Asked, by: &mut Holding<'_>) -> Result<Found<S>, Malformed> {
        let Done::Read(read) = done else {
            return Err(Malformed::Kind);
        };
        Found::parse(read, &set, by)
    }
}

/// A [`Read`] of an MSAA object, which answers its node as MSAA's own: a reader that
/// answers another breaks a rule.
#[derive(Debug)]
pub struct ReadMsaaNode<S: ReadAs>(Read<S>);

impl<S: PropertySet> ReadMsaaNode<S> {
    /// Reads `subject`.
    #[must_use]
    pub fn of(subject: batch::Subject<MsaaNodeRef>) -> Self {
        Self(Read::of(subject))
    }
}

impl<S: ReadAs> sealed::Sealed for ReadMsaaNode<S> {}

impl<S: ReadAs> Step for ReadMsaaNode<S> {
    type Answer = Found<S, MsaaNodeRef>;
    type Condition = <Read<S> as Step>::Condition;
    type Kept = S::Asked;

    fn kept(&self) -> S::Asked {
        self.0.kept()
    }

    fn op(self, when: Option<Self::Condition>) -> Op {
        self.0.op(when)
    }

    fn parse(
        done: Done,
        set: S::Asked,
        by: &mut Holding<'_>,
    ) -> Result<Found<S, MsaaNodeRef>, Malformed> {
        let Done::Read(ReaderNodeAnswer { node, values }) = done else {
            return Err(Malformed::Kind);
        };
        let ReaderNodeRef::Msaa(node) = node else {
            return Err(Malformed::Kind);
        };
        Found::parse(ReaderNodeAnswer { node, values }, &set, by)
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
    type Kept = ();

    fn kept(&self) {}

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
            controls: asked_of_uia::<S, _>(&self.set),
            char_offset: self.char_offset,
        };
        BatchStep { step, when }.into()
    }

    fn parse(done: Done, (): (), by: &mut Holding<'_>) -> Result<FormattedChunks<S>, Malformed> {
        let Done::ReadTextWithFormatting(read) = done else {
            return Err(Malformed::Kind);
        };
        read.parse(by)
    }
}

/// The properties asked of a node a step answers, each in the list of the APIs
/// that read it.
pub(super) fn asked<S: ReadAs>(set: &S::Asked) -> ReadSet<NodeRef> {
    ReadSet::<NodeRef>::of(&S::properties(set))
}

/// The same of a step that answers only UI Automation elements.
pub(super) fn asked_of_uia<S: ReadAs, R: Slot<Uia = Can<true>>>(set: &S::Asked) -> ReadSet<R> {
    ReadSet::of_an_element(&S::properties(set))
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

impl<S: ReadAs, N: Slot> Found<S, N> {
    /// The node `read` answers, its properties those `set` asks of a
    /// node of its API: one its API has no read for was not asked, and is
    /// none to the set. Core holds its node only once the rest is right.
    pub(in crate::peer) fn parse(
        read: ReaderNodeAnswer<N>,
        set: &S::Asked,
        by: &mut Holding<'_>,
    ) -> Result<Self, Malformed> {
        let ReaderNodeAnswer { node, mut values } = read;
        let of: ReaderNodeRef = node.clone().into();
        let identity = Identity::take(&of, &mut values)?;
        let window = of.window().ok_or(Malformed::Windowless)?;
        let api = NodeApi::of(&of);
        let read = S::of_node(set, api, values).map_err(|_mismatch| Malformed::Properties)?;
        Ok(Self {
            node: node.into_core(by),
            window,
            identity,
            read,
        })
    }
}

impl<S> From<Found<S, MsaaNodeRef>> for Found<S> {
    fn from(found: Found<S, MsaaNodeRef>) -> Self {
        Self {
            node: found.node.into(),
            window: found.window,
            identity: found.identity,
            read: found.read,
        }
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
