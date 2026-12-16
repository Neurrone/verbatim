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
use super::program::NodeWindow;
use super::properties::{NodeApi, ReadSet};
use super::read::{PropertyRead, PropertyReads, answers_in_order};
use super::reference::{Holding, IntoCore as _, NodeRef};
use super::set::PropertySet;
use verbatim_model::ActionName;
use verbatim_model::objects::Probe;

pub use super::batch::{
    Activate, Caret, ComparePoints, CompareSelection, FindText, IsOneOf, Locate, Move,
    MoveBySentence, ReadColours, ReadRange, ReadText, Select, TakeFocus, Test, Visible,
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
///     fn parse(_done: Done, _by: &mut Holding<'_>) -> Result<(), Malformed> {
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

    /// Its answer, parsed once, its references held by `by`.
    ///
    /// # Errors
    ///
    /// [`Malformed`] when `done` is not an answer to it.
    fn parse(done: Done, by: &mut Holding<'_>) -> Result<Self::Answer, Malformed>;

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

    fn parse(done: Done, by: &mut Holding<'_>) -> Result<Option<S::Answer>, Malformed> {
        S::parse(done, by).map(Some)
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

            fn parse(done: Done, $by: &mut Holding<'_>) -> Result<$answer, Malformed> {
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
        Test => Tested,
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
            set: with_identity::<S>(),
        };
        BatchStep { step, when }.into()
    }

    fn parse(done: Done, by: &mut Holding<'_>) -> Result<S, Malformed> {
        ReadNode::<S>::parse(done, by).map(|found| found.read)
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

    fn parse(done: Done, by: &mut Holding<'_>) -> Result<Found<S>, Malformed> {
        match done {
            Done::Read(read) => Found::parse(read, by),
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
            | Done::Visible(_)
            | Done::Move(_)
            | Done::FindText(_)
            | Done::ReadColours(_)
            | Done::ComparePoints(_) => Err(Malformed::Kind),
        }
    }
}

/// The properties asked of a node a step answers: the set's, then those of
/// its identity, each in the list of the APIs that read it.
fn with_identity<S: PropertySet>() -> ReadSet<NodeRef> {
    ReadSet::of(&[S::PROPERTIES, &Identity::PROPERTIES].concat())
}

/// A node a step found, with the set it read.
#[derive(Debug)]
pub struct Found<S, N = NodeRef> {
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
    /// The node `read` answers, its properties those the set asks of a
    /// node of its API: one its API has no read for was not asked, and is
    /// none to the set. Core holds its node only once the rest is right.
    fn parse(mut read: NodeRead, by: &mut Holding<'_>) -> Result<Self, Malformed> {
        let identity = Identity::take(&read.node, &mut read.values)?;
        let api = NodeApi::of(&read.node);
        let asked = ReadSet::of(S::PROPERTIES).asked_of(api);
        let values = answers_in_order(&asked, read.values);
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
            node: read.node.into_core(by),
            window: read.window,
            identity,
            read: set,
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
        => $answer:ty, |$done:ident, $by:ident| $parse:expr
    );+ $(;)?) => {
        $(
            $(#[$doc])*
            #[derive(Debug)]
            pub struct $step<S> {
                /// Where it starts.
                pub subject: batch::Subject<NodeRef>,
                $( $(#[$field_doc])* pub $field: $type, )+
                /// The properties of each node.
                pub set: PhantomData<fn() -> S>,
            }

            impl<S> sealed::Sealed for $step<S> {}

            impl<S: PropertySet> GivesNodes for $step<S> {
                type Node = NodeRef;
            }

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

                fn parse(done: Done, $by: &mut Holding<'_>) -> Result<$answer, Malformed> {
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
    } => Vec<Found<S>>, |nodes, by| {
        nodes.into_iter().map(|node| Found::parse(node, by)).collect()
    };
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
    => Walked<S>, |walked, by| Walked::parse(walked, by);
    /// Its subject's descendants, in tree order.
    Descendants {
        /// How it walks.
        walk: Walk,
    } => Tree<S>, |walked, by| Tree::parse(walked, by);
}

/// An [`Ancestors`]' answer.
#[derive(Debug)]
pub struct Walked<S, N = NodeRef> {
    /// The ancestors, nearest first.
    pub ancestors: Vec<Found<S, N>>,
    /// Where the walk ended.
    pub end: WalkEnd,
    /// The provider probes it made, for Core to write as its verdicts.
    pub probes: Vec<Probe>,
}

/// What the listener read of an event's element, of set `S`, and of its
/// ancestors, of set `A`. It has no node, since the listener can't watch
/// one.
#[derive(Debug)]
pub struct Heard<S, A> {
    /// The element.
    pub element: Found<S, ()>,
    /// Its ancestors, or why they could not be read.
    pub ancestors: Result<Walked<A, ()>, StepFailed>,
}

impl<S, A> Heard<S, A> {
    /// What was read, without the nodes.
    pub(super) fn of(element: Found<S>, ancestors: Result<Walked<A>, StepFailed>) -> Self {
        let without_nodes = |walked: Walked<A>| {
            let ancestors = walked.ancestors.into_iter();
            Walked {
                ancestors: ancestors.map(Found::without_node).collect(),
                end: walked.end,
                probes: walked.probes,
            }
        };
        Self {
            element: element.without_node(),
            ancestors: ancestors.map(without_nodes),
        }
    }
}

impl<S: PropertySet> Walked<S> {
    fn parse(walked: Ancestry, by: &mut Holding<'_>) -> Result<Self, Malformed> {
        let ancestors = walked.ancestors.into_iter();
        let ancestors = ancestors.map(|node| Found::parse(node, by));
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
    fn parse(walked: Descended, by: &mut Holding<'_>) -> Result<Self, Malformed> {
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
                node: Found::parse(each.node, by)?,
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
