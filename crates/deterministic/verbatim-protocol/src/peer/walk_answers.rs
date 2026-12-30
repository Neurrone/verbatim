//! The walk kinds' answers as they travel,
//! and the parts of them
//! that Core's forms share. A place in an answer is an index here, checked
//! once as Core's step takes it ([`super::walk_steps`]).

use serde::{Deserialize, Serialize};
use verbatim_model::WindowHandle;
use verbatim_model::objects::Probe;
use verbatim_names_ids::NamesIds;

use super::batch::Malformed;
use super::failure::NoAnswer;
use super::ids::names_no_ids;
use super::read::PropertyReads;
use super::reference::{CoreRef, Holding, IntoCore, NodeRef, ReaderRef, UiaNode};
use super::subject::Slot;

/// The kind of a paused [`Subtree::Raw`](super::walk::Subtree::Raw).
#[derive(Debug)]
pub enum PausedTree {}

/// The kind of a paused [`Subtree::Uia`](super::walk::Subtree::Uia).
#[derive(Debug)]
pub enum PausedUiaTree {}

/// A node as a step answers it, typed by the reference type the step
/// answers. Its nearest window travels in its reference.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
#[serde(bound(serialize = "R: Slot", deserialize = "R: Slot"))]
pub struct ReaderNodeAnswer<R: Slot> {
    /// The node.
    pub node: R::Reader,
    /// Its properties.
    pub values: PropertyReads,
}

/// A [`ReaderNodeAnswer`] Core holds.
#[derive(Debug)]
pub struct NodeAnswer<R> {
    /// The node.
    pub node: R,
    /// Its properties.
    pub values: PropertyReads,
}

impl<R: Slot> IntoCore for ReaderNodeAnswer<R> {
    type Core = NodeAnswer<R>;

    fn into_core(self, by: &mut Holding<'_>) -> NodeAnswer<R> {
        let Self { node, values } = self;
        NodeAnswer {
            node: node.into_core(by),
            values,
        }
    }
}

/// A [`Test`](super::batch::Test)'s answer.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub struct ReaderTested {
    /// Whether the subject matched.
    pub matched: bool,
    /// The subject, with what the test read.
    pub node: ReaderNodeAnswer<NodeRef>,
}

/// A [`ReaderTested`] Core holds.
#[derive(Debug)]
pub struct Tested {
    /// Whether the subject matched.
    pub matched: bool,
    /// The subject, with what the test read.
    pub node: NodeAnswer<NodeRef>,
}

impl IntoCore for ReaderTested {
    type Core = Tested;

    fn into_core(self, by: &mut Holding<'_>) -> Tested {
        let Self { matched, node } = self;
        Tested {
            matched,
            node: node.into_core(by),
        }
    }
}

/// A [`PathFrom`](super::walk::PathFrom)'s answer.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
#[serde(bound(serialize = "R: Slot", deserialize = "R: Slot"))]
pub enum ReaderPathAnswer<R: Slot> {
    /// The node it reaches.
    Node(ReaderNodeAnswer<R>),
    /// A relation that gave no node.
    Missed {
        /// Its place in the path.
        at: u8,
    },
    /// A relation the listener took into a window read through MSAA, which it
    /// does not read: the program's outpost goes on from that window's object
    /// with the rest of the path (ADR 0003, "A UI Automation focus read").
    Msaa {
        /// Its place in the path.
        at: u8,
        /// The window.
        window: WindowHandle,
    },
    /// What a [`PathFrom::Each`](super::walk::PathFrom::Each) found from each
    /// start, in their order, or why nothing was: the start is released or its
    /// window is gone, or it or the node reached could not be read. An object gone
    /// from a window that stands, and an element whose program has ended, are
    /// found gone only by the first relation's call, so on a path with one each is
    /// answered as from one start: `Missed` at 0, as where there is no such node,
    /// or for an MSAA object's parent perhaps the window above. A call that timed
    /// out fails the step instead, since the application answers no later start
    /// either.
    Each(Vec<Result<ReaderPathEnd<R>, NoAnswer>>),
}

/// Where one path ends, as [`ReaderPathAnswer`] says of a path from one start.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
#[serde(bound(serialize = "R: Slot", deserialize = "R: Slot"))]
pub enum ReaderPathEnd<R: Slot> {
    /// The node it reaches.
    Node(ReaderNodeAnswer<R>),
    /// A relation that gave no node, by its place in the path.
    Missed {
        /// Its place in the path.
        at: u8,
    },
    /// A relation the listener took into a window read through MSAA.
    Msaa {
        /// Its place in the path.
        at: u8,
        /// The window.
        window: WindowHandle,
    },
}

impl<R: Slot> From<ReaderPathEnd<R>> for ReaderPathAnswer<R> {
    fn from(end: ReaderPathEnd<R>) -> Self {
        match end {
            ReaderPathEnd::Node(node) => Self::Node(node),
            ReaderPathEnd::Missed { at } => Self::Missed { at },
            ReaderPathEnd::Msaa { at, window } => Self::Msaa { at, window },
        }
    }
}

impl<R: Slot> ReaderPathAnswer<R> {
    /// Where the path from one start ended, `None` for one from several.
    pub(super) fn alone(self) -> Option<ReaderPathEnd<R>> {
        Some(match self {
            Self::Node(node) => ReaderPathEnd::Node(node),
            Self::Missed { at } => ReaderPathEnd::Missed { at },
            Self::Msaa { at, window } => ReaderPathEnd::Msaa { at, window },
            Self::Each(_) => return None,
        })
    }
}

/// An [`Ancestors::Raw`](super::walk::Ancestors::Raw)'s answer.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub struct ReaderCrossingWalkAnswer {
    /// The nodes, nearest first: a window whose own MSAA object could not be
    /// fetched among them, as NVDA's plain `Window`.
    pub nodes: Vec<ReaderNodeAnswer<NodeRef>>,
    /// Where the walk ended.
    pub end: ReaderCrossingWalkEnd,
    /// The provider probes it made of windows no class or verdict decided,
    /// for Core to write as its verdicts.
    pub probes: Vec<Probe>,
}

/// Declares where a walk up across windows ends, as it travels and as Core
/// holds it, with the turn of the first into the second.
macro_rules! crossing_end {
    (
        $(#[$reader_doc:meta])* $reader:ident,
        $(#[$core_doc:meta])* $core:ident {
            $( $(#[$doc:meta])* $variant:ident $( ( $held:ty ) )? $( { $( $(#[$field_doc:meta])* $field:ident : $type:ty ),+ $(,)? } )?, )+
        }
    ) => {
        $(#[$reader_doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
        pub enum $reader {
            /// At the node at this place in the request's `before`, which is
            /// not among the nodes.
            Before(u32),
            $( $(#[$doc])* $variant $( ( $held ) )? $( { $( $(#[$field_doc])* $field: $type, )+ } )?, )+
        }

        $(#[$core_doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum $core {
            /// At the node at this place in the request's `before`, which is
            /// not among the nodes.
            Before(StopPlace),
            $( $(#[$doc])* $variant $( ( $held ) )? $( { $( $(#[$field_doc])* $field: $type, )+ } )?, )+
        }
    };
}

crossing_end! {
    /// Where an [`Ancestors::Raw`](super::walk::Ancestors::Raw) ended.
    ReaderCrossingWalkEnd,
    /// A [`ReaderCrossingWalkEnd`] Core holds, its place one of the list the
    /// request gave.
    CrossingWalkEnd {
        /// At a node that holds the request's `at`, the last node.
        Matched,
        /// At the most nodes it was to answer, the last node.
        Most,
        /// At the top.
        Exhausted,
        /// At a window below the process boundary: the chain goes on by plain
        /// windows.
        ProcessBoundary,
        /// At a step up that has no answer, so, where the walk does not go on
        /// by window: the application did not answer in time, or the window
        /// above went as it was read. It names the window above the last
        /// node's, `None` when there is none.
        ParentFailed {
            /// Why the step has no answer.
            why: NoAnswer,
            /// The window above.
            from: Option<WindowHandle>,
        },
        /// At a plain window, whose parents Core reads by window: the chain
        /// goes on from this one.
        PlainFrom(WindowHandle),
        /// At a window read through MSAA, at which the listener's walk of a UI
        /// Automation focus stops: the program's outpost goes on from this
        /// window's client object (ADR 0003, "A UI Automation focus read").
        Msaa(WindowHandle),
    }
}

impl ReaderCrossingWalkEnd {
    /// Core's form of it, for a request whose `before` held `stops` nodes.
    ///
    /// # Errors
    ///
    /// [`Malformed::Walk`] for a place past them.
    pub(super) fn parsed(self, stops: usize) -> Result<CrossingWalkEnd, Malformed> {
        Ok(match self {
            Self::Before(place) => CrossingWalkEnd::Before(StopPlace(within(place, stops)?)),
            Self::Matched => CrossingWalkEnd::Matched,
            Self::Most => CrossingWalkEnd::Most,
            Self::Exhausted => CrossingWalkEnd::Exhausted,
            Self::ProcessBoundary => CrossingWalkEnd::ProcessBoundary,
            Self::ParentFailed { why, from } => CrossingWalkEnd::ParentFailed { why, from },
            Self::PlainFrom(window) => CrossingWalkEnd::PlainFrom(window),
            Self::Msaa(window) => CrossingWalkEnd::Msaa(window),
        })
    }
}

/// `place` as an index into a list of `length`.
pub(super) fn within(place: impl TryInto<usize>, length: usize) -> Result<usize, Malformed> {
    let place = place.try_into().ok().filter(|place| *place < length);
    place.ok_or(Malformed::Walk)
}

/// A place in the list of nodes a request stops before, as only its
/// answer's parse makes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StopPlace(usize);

impl StopPlace {
    /// The entry at it of `list`, what Core keeps for each node the request
    /// named, in the request's order; `None` when that is another list.
    #[must_use]
    pub fn of<T>(self, list: &[T]) -> Option<&T> {
        list.get(self.0)
    }
}

/// Why a subtree's walk paused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PauseWhy {
    /// At a node the request pauses at, the last node of this part.
    Matched,
    /// At the most nodes one request of it reaches.
    Budget,
}

/// What ends a subtree's walk whole before its tree does: a tree that holds
/// itself, which has no other end.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StopWhy {
    /// An object the walk had reached already.
    Repeated,
    /// An object past level [`Depth::MAX`](super::walk::Depth::MAX).
    TooDeep,
}

/// Where a subtree's walk of the paused kind `P` ended, or paused.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
#[serde(bound = "")]
pub enum ReaderTreeEnd<P> {
    /// At the tree's end.
    Done,
    /// Paused, held by the reader until a resume takes it.
    Paused {
        /// Why.
        why: PauseWhy,
        /// The walk.
        walk: ReaderRef<P>,
    },
    /// Whole, before the tree's end; what was read is answered.
    Stopped(StopWhy),
}

/// A node of a subtree's walk.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
#[serde(bound(serialize = "R: Slot", deserialize = "R: Slot"))]
pub struct TreeNode<R: Slot> {
    /// The node.
    pub node: ReaderNodeAnswer<R>,
    /// The place of the node it lies under, counted over every part of the
    /// walk; `None` under the start.
    pub parent: Option<u32>,
}

/// The answer of a [`Subtree::Raw`](super::walk::Subtree::Raw), or of one
/// part of it.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub struct ReaderTreeAnswer {
    /// The nodes, in the walk's order.
    pub nodes: Vec<TreeNode<NodeRef>>,
    /// The probes it made of windows it crossed into that neither class nor
    /// verdict decided.
    pub probes: Vec<Probe>,
    /// Where it ended.
    pub end: ReaderTreeEnd<PausedTree>,
}

/// The answer of a [`Subtree::Uia`](super::walk::Subtree::Uia), or of one
/// part of it.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub struct ReaderUiaTreeAnswer {
    /// The nodes, in the walk's order.
    pub nodes: Vec<TreeNode<CoreRef<UiaNode>>>,
    /// Where it ended.
    pub end: ReaderTreeEnd<PausedUiaTree>,
}

/// The answer of a [`Subtree`](super::walk::Subtree), or of a
/// [`Resume`](super::walk::Resume) of one.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub enum SubtreeAnswer {
    /// Of a [`Subtree::Raw`](super::walk::Subtree::Raw).
    Tree(ReaderTreeAnswer),
    /// Of a [`Subtree::Uia`](super::walk::Subtree::Uia).
    Uia(ReaderUiaTreeAnswer),
}

names_no_ids!(PauseWhy, ReaderCrossingWalkEnd, StopWhy);
