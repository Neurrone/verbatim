//! The typed steps a job writes into a [`Plan`](super::plan::Plan), each
//! with its answer's type. Most are the steps as they travel; those that
//! read properties are generic over the set they read
//! (`docs/design/rewrite/design.md`, "Parsing at the boundary").

use std::marker::PhantomData;

use super::batch::{
    self, Ancestry, CaretAt, Chunks, Descended, Done, Malformed, Moved, NodeRead, Op, Order,
    SentenceMoved, Tested, VisibleText, Vitals, Walk, WalkEnd,
};
use super::ids::{IdRef, Node};
use super::set::PropertySet;
use crate::ActionName;
use crate::request::{FollowGroup, NodeWindow};

pub use super::batch::{
    Activate, Barrier, Caret, ComparePoints, CompareSelection, FindText, Followed, IsOneOf, Locate,
    Move, MoveBySentence, Ping, ReadColours, ReadRange, ReadText, Select, Test, Visible,
    WaitForCaret,
};

/// Keeps [`Step`] and [`Asks`](super::plan::Asks) to the types declared here.
pub(super) mod sealed {
    /// What only those types are.
    pub trait Sealed {}
}

/// A step that ends with its batch: every step but [`Follow`].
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
///
///     fn op(self) -> Op {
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

    /// The step as it travels.
    fn op(self) -> Op;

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

    fn op(self) -> Op {
        self.0.op()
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

    fn op(self) -> Op {
        self.0.into()
    }

    fn parse(done: Done) -> Result<batch::Waited, Malformed> {
        match done {
            Done::WaitForCaret(waited) => Ok(waited),
            _ => Err(Malformed::Kind),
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

                fn op(self) -> Op {
                    self.into()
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
    Ping => Vitals,
    Barrier => (),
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

    fn op(self) -> Op {
        batch::Read {
            subject: self.subject,
            set: S::PROPERTIES.to_vec(),
        }
        .into()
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

    fn op(self) -> Op {
        self.0.op()
    }

    fn parse(done: Done) -> Result<Found<S>, Malformed> {
        match done {
            Done::Read(read) => Found::parse(read),
            _ => Err(Malformed::Kind),
        }
    }
}

/// A node a step found, with the set it read.
#[derive(Debug)]
pub struct Found<S> {
    /// The node.
    pub node: IdRef<Node>,
    /// Its nearest window.
    pub window: NodeWindow,
    /// Its properties.
    pub read: S,
}

impl<S: PropertySet> Found<S> {
    fn parse(read: NodeRead) -> Result<Self, Malformed> {
        Ok(Self {
            node: read.node,
            window: read.window,
            read: S::parse(read.values).map_err(|_mismatch| Malformed::Properties)?,
        })
    }
}

/// Declares the steps that walk from a subject and read a set of each node.
macro_rules! walks {
    ($(
        $(#[$doc:meta])*
        $step:ident { $( $(#[$field_doc:meta])* $field:ident : $type:ty ),+ $(,)? }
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

                fn op(self) -> Op {
                    batch::$step {
                        subject: self.subject,
                        $( $field: self.$field, )+
                        set: S::PROPERTIES.to_vec(),
                    }
                    .into()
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
    } => Line<S>, |walked| Line::parse(walked);
    /// Its subject's descendants, in tree order.
    Descendants {
        /// How it walks.
        walk: Walk,
    } => Tree<S>, |walked| Tree::parse(walked);
}

/// An [`Ancestors`]' answer.
#[derive(Debug)]
pub struct Line<S> {
    /// The ancestors, nearest first.
    pub ancestors: Vec<Found<S>>,
    /// Where the walk ended.
    pub end: WalkEnd,
}

impl<S: PropertySet> Line<S> {
    fn parse(walked: Ancestry) -> Result<Self, Malformed> {
        let ancestors = walked.ancestors.into_iter().map(Found::parse);
        Ok(Self {
            ancestors: ancestors.collect::<Result<_, _>>()?,
            end: walked.end,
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
    pub parent: Option<u32>,
    /// Which start it lies under.
    pub root: u32,
}

impl<S: PropertySet> Tree<S> {
    fn parse(walked: Descended) -> Result<Self, Malformed> {
        let nodes = walked.nodes.into_iter().map(|each| {
            Ok(Branch {
                node: Found::parse(each.node)?,
                parent: each.parent,
                root: each.root,
            })
        });
        Ok(Self {
            nodes: nodes.collect::<Result<_, _>>()?,
            complete: walked.complete,
        })
    }
}

/// A follow of a node: a request that lasts until the node is gone, its peer
/// ends or its owner lets it go. Only a record asks one.
#[derive(Debug)]
pub struct Follow(Followed);

impl sealed::Sealed for Follow {}

impl Follow {
    /// Follows `node` for the events of `group`.
    #[must_use]
    pub fn of(node: &IdRef<Node>, group: FollowGroup, extra: Option<&IdRef<Node>>) -> Self {
        Self(Followed::Object {
            node: node.clone(),
            group,
            extra: extra.cloned(),
        })
    }

    pub(super) fn into_followed(self) -> Followed {
        self.0
    }
}
