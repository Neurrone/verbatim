//! The typed steps a job writes into a [`Plan`](super::plan::Plan), each
//! with its answer's type. Most are the steps as they travel; those that
//! read properties are generic over the set they read
//! (`docs/design/rewrite/design.md`, "Parsing at the boundary").

use std::marker::PhantomData;

use super::batch::{
    self, Ancestry, BatchStep, CaretAt, Chunks, Conditioned, Descended, Done, Guard, Malformed,
    Moved, NodeRead, Op, Order, SentenceMoved, Tested, VisibleText, Walk, WalkEnd,
};
use super::failure::StepFailed;
use super::identity::Identity;
use super::ids::{IdRef, Node};
use super::program::NodeWindow;
use super::set::PropertySet;
use crate::ActionName;
use crate::property::PropertyId;
use crate::request::Probe;

pub use super::batch::{
    Activate, Caret, ComparePoints, CompareSelection, FindText, IsOneOf, Locate, Move,
    MoveBySentence, ReadColours, ReadRange, ReadText, Select, TakeFocus, Test, Visible,
    WaitForCaret,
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
/// use verbatim_model::peer::batch::{Done, Malformed, Op};
/// use verbatim_model::peer::step::Step;
///
/// struct Mine(Op);
///
/// impl Step for Mine {
///     type Answer = ();
///     type Condition = verbatim_model::peer::batch::Condition;
///
///     fn op(self, _when: Option<Self::Condition>) -> Op {
///         self.0
///     }
///
///     fn parse(_done: Done) -> Result<(), Malformed> {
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

    /// Its answer, parsed once.
    ///
    /// # Errors
    ///
    /// [`Malformed`] when `done` is not an answer to it.
    fn parse(done: Done) -> Result<Self::Answer, Malformed>;

    /// Its answer when its condition does not hold; `None` for a step with
    /// no condition.
    #[must_use]
    fn skipped() -> Option<Self::Answer> {
        None
    }
}

/// A step with a condition: it answers `None` when that does not hold.
#[derive(Debug)]
pub struct If<S>(pub(super) S);

impl<S> sealed::Sealed for If<S> {}

impl<S: Step> Step for If<S> {
    type Answer = Option<S::Answer>;
    type Condition = S::Condition;

    fn op(self, when: Option<Self::Condition>) -> Op {
        self.0.op(when)
    }

    fn parse(done: Done) -> Result<Option<S::Answer>, Malformed> {
        S::parse(done).map(Some)
    }

    fn skipped() -> Option<Option<S::Answer>> {
        Some(None)
    }
}

/// The watch that an [`AfterKey`](super::plan::AfterKey) begins with.
#[derive(Debug)]
pub struct CaretWatch(pub(super) WaitForCaret);

impl sealed::Sealed for CaretWatch {}

impl Step for CaretWatch {
    type Answer = batch::Waited;
    type Condition = <WaitForCaret as Conditioned>::Condition;

    fn op(self, when: Option<Self::Condition>) -> Op {
        BatchStep { step: self.0, when }.into()
    }

    fn parse(done: Done) -> Result<batch::Waited, Malformed> {
        match done {
            Done::WaitForCaret(waited) => Ok(waited),
            Done::Read(_)
            | Done::Test(_)
            | Done::Related(_)
            | Done::Ancestors(_)
            | Done::Descendants(_)
            | Done::IsOneOf(_)
            | Done::Activate(_)
            | Done::TakeFocus(())
            | Done::Caret(_)
            | Done::ReadText(_)
            | Done::ReadRange(_)
            | Done::CompareSelection(_)
            | Done::Select(_)
            | Done::Locate(_)
            | Done::MoveBySentence(_)
            | Done::Visible(_)
            | Done::Move(_)
            | Done::FindText(_)
            | Done::ReadColours(_)
            | Done::ComparePoints(_) => Err(Malformed::Kind),
        }
    }
}

/// Implements [`Step`] for the steps that travel as they are written.
macro_rules! plain {
    ($($step:ident => $answer:ty),+ $(,)?) => {
        $(
            impl sealed::Sealed for $step {}

            impl Step for $step {
                type Answer = $answer;
                type Condition = <$step as Conditioned>::Condition;

                fn op(self, when: Option<Self::Condition>) -> Op {
                    BatchStep { step: self, when }.into()
                }

                fn parse(done: Done) -> Result<$answer, Malformed> {
                    match done {
                        Done::$step(answer) => Ok(answer),
                        _ => Err(Malformed::Kind),
                    }
                }
            }
        )+
    };
}

plain! {
    Test => Tested,
    IsOneOf => Option<u32>,
    Activate => Option<ActionName>,
    TakeFocus => (),
    Caret => CaretAt,
    ReadText => Chunks,
    ReadRange => batch::RangeText,
    CompareSelection => crate::SelectionDifference,
    Select => super::message::Time,
    Locate => batch::Located,
    MoveBySentence => SentenceMoved,
    Visible => VisibleText,
    Move => Moved,
    FindText => Vec<batch::FoundText>,
    ReadColours => Vec<Vec<crate::TerminalColourRun>>,
    ComparePoints => Order,
}

/// The object whose properties the set `S` reads.
#[derive(Debug)]
pub struct Read<S> {
    subject: batch::Subject,
    set: PhantomData<fn() -> S>,
}

impl<S> Read<S> {
    /// Reads `subject`.
    #[must_use]
    pub fn of(subject: impl Into<batch::Subject>) -> Self {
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
            set: with_identity::<S>(),
        };
        BatchStep { step, when }.into()
    }

    fn parse(done: Done) -> Result<S, Malformed> {
        ReadNode::<S>::parse(done).map(|found| found.read)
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

    fn parse(done: Done) -> Result<Found<S>, Malformed> {
        match done {
            Done::Read(read) => Found::parse(read),
            Done::Test(_)
            | Done::Related(_)
            | Done::Ancestors(_)
            | Done::Descendants(_)
            | Done::IsOneOf(_)
            | Done::Activate(_)
            | Done::TakeFocus(())
            | Done::Caret(_)
            | Done::ReadText(_)
            | Done::ReadRange(_)
            | Done::CompareSelection(_)
            | Done::Select(_)
            | Done::Locate(_)
            | Done::MoveBySentence(_)
            | Done::WaitForCaret(_)
            | Done::Visible(_)
            | Done::Move(_)
            | Done::FindText(_)
            | Done::ReadColours(_)
            | Done::ComparePoints(_) => Err(Malformed::Kind),
        }
    }
}

/// The properties asked of a node a step answers: the set's, then those of
/// its identity.
fn with_identity<S: PropertySet>() -> Vec<PropertyId> {
    [S::PROPERTIES, &Identity::PROPERTIES].concat()
}

/// A node a step found, with the set it read.
#[derive(Debug)]
pub struct Found<S, N = IdRef<Node>> {
    /// The node, `()` in what the listener read of an event's element.
    pub node: N,
    /// Its nearest window.
    pub window: NodeWindow,
    /// Which object it is, `None` when nothing tells it from another.
    pub identity: Option<Identity>,
    /// Its properties.
    pub read: S,
}

impl<S: PropertySet> Found<S> {
    fn parse(mut read: NodeRead) -> Result<Self, Malformed> {
        Ok(Self {
            node: read.node,
            window: read.window,
            identity: Identity::take(&mut read.values)?,
            read: S::parse(read.values).map_err(|_mismatch| Malformed::Properties)?,
        })
    }
}

impl<S> Found<S> {
    /// What was read, without the node.
    fn without_node(self) -> Found<S, ()> {
        Found {
            node: (),
            window: self.window,
            identity: self.identity,
            read: self.read,
        }
    }
}

/// Declares the steps that walk from a subject and read a set of each node.
macro_rules! walks {
    ($(
        $(#[$doc:meta])*
        $step:ident { $( $(#[$field_doc:meta])* $field:ident : $type:ty ),+ $(,)? }
        $(sent { $($sent:ident),+ })?
        => $answer:ty, |$done:ident| $parse:expr
    );+ $(;)?) => {
        $(
            $(#[$doc])*
            #[derive(Debug)]
            pub struct $step<S> {
                /// Where it starts.
                pub subject: batch::Subject,
                $( $(#[$field_doc])* pub $field: $type, )+
                /// The properties of each node.
                pub set: PhantomData<fn() -> S>,
            }

            impl<S> sealed::Sealed for $step<S> {}

            impl<S: PropertySet> Step for $step<S> {
                type Answer = $answer;
                type Condition = <batch::$step as Conditioned>::Condition;

                fn op(self, when: Option<Self::Condition>) -> Op {
                    let step = batch::$step {
                        subject: self.subject,
                        $( $field: self.$field, )+
                        $($( $sent: Vec::new(), )+)?
                        set: with_identity::<S>(),
                    };
                    BatchStep { step, when }.into()
                }

                fn parse(done: Done) -> Result<$answer, Malformed> {
                    match done {
                        Done::$step($done) => $parse,
                        _ => Err(Malformed::Kind),
                    }
                }
            }
        )+
    };
}

walks! {
    /// The objects one step away from its subject.
    Related {
        /// Which way.
        relation: batch::Relation,
    } => Vec<Found<S>>, |nodes| nodes.into_iter().map(Found::parse).collect();
    /// Its subject's ancestors, nearest first.
    Ancestors {
        /// Where the walk stops; empty walks to the top.
        until: Vec<batch::Known>,
        /// The most ancestors.
        depth: u32,
        /// Whether the subject is the first of them, and may itself be met.
        include_subject: bool,
    }
    // Core's standing verdicts on the windows the walk may cross, which
    // the request is given as it is sent (`Prepared::with_verdicts`).
    sent { verdicts }
    => Line<S>, |walked| Line::parse(walked);
    /// Its subject's descendants, in tree order.
    Descendants {
        /// How it walks.
        walk: Walk,
    } => Tree<S>, |walked| Tree::parse(walked);
}

/// An [`Ancestors`]' answer.
#[derive(Debug)]
pub struct Line<S, N = IdRef<Node>> {
    /// The ancestors, nearest first.
    pub ancestors: Vec<Found<S, N>>,
    /// Where the walk ended.
    pub end: WalkEnd,
    /// The provider probes it made, for Core to write as its verdicts.
    pub probes: Vec<Probe>,
}

/// What the listener read of an event's element. It has no node, since the
/// listener can't watch one.
#[derive(Debug)]
pub struct Heard<S> {
    /// The element.
    pub element: Found<S, ()>,
    /// Its ancestors, or why they could not be read.
    pub line: Result<Line<S, ()>, StepFailed>,
}

impl<S> Heard<S> {
    /// What was read, without the nodes.
    pub(super) fn of(element: Found<S>, line: Result<Line<S>, StepFailed>) -> Self {
        let without_nodes = |line: Line<S>| {
            let ancestors = line.ancestors.into_iter();
            Line {
                ancestors: ancestors.map(Found::without_node).collect(),
                end: line.end,
                probes: line.probes,
            }
        };
        Self {
            element: element.without_node(),
            line: line.map(without_nodes),
        }
    }
}

impl<S: PropertySet> Line<S> {
    fn parse(walked: Ancestry) -> Result<Self, Malformed> {
        let ancestors = walked.ancestors.into_iter().map(Found::parse);
        Ok(Self {
            ancestors: ancestors.collect::<Result<_, _>>()?,
            end: walked.end,
            probes: walked.probes,
        })
    }
}

/// A [`Descendants`]' answer.
#[derive(Debug)]
pub struct Tree<S> {
    /// The nodes, in tree order.
    pub nodes: Vec<Branch<S>>,
    /// Whether the walk visited every node it was asked to.
    pub complete: bool,
}

/// One node of a [`Tree`].
#[derive(Debug)]
pub struct Branch<S> {
    /// The node.
    pub node: Found<S>,
    /// Its parent's place in the list, when answered.
    pub parent: Option<NodePlace>,
    /// Which start it lies under.
    pub root: u32,
}

/// The place in its [`Tree`] of a node's parent: an earlier node under the
/// same start, as only the tree's parse makes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NodePlace(usize);

impl NodePlace {
    /// The parent's place in the tree's nodes.
    #[must_use]
    pub const fn get(self) -> usize {
        self.0
    }
}

impl<S: PropertySet> Tree<S> {
    /// Each node, its parent checked to come earlier under the same start,
    /// and the starts checked not to go back.
    fn parse(walked: Descended) -> Result<Self, Malformed> {
        let mut nodes: Vec<Branch<S>> = Vec::with_capacity(walked.nodes.len());
        for each in walked.nodes {
            let after = nodes.last().map_or(0, |last| last.root);
            if each.root < after {
                return Err(Malformed::Tree);
            }
            let parent = match each.parent {
                None => None,
                Some(place) => {
                    let place = usize::try_from(place).ok();
                    match place.and_then(|place| Some((place, nodes.get(place)?))) {
                        Some((place, parent)) if parent.root == each.root => Some(NodePlace(place)),
                        _ => return Err(Malformed::Tree),
                    }
                }
            };
            nodes.push(Branch {
                node: Found::parse(each.node)?,
                parent,
                root: each.root,
            });
        }
        Ok(Self {
            nodes,
            complete: walked.complete,
        })
    }
}
