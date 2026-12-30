//! The walk kinds' requests:
//! each walk is one kind, a variant per tree it can walk. `Raw` walks NVDA's
//! relations, each object in its window's API (`correctAPIForRelation`,
//! `NVDAObjects/window/__init__.py` 319 to 330); `Uia` walks a UI Automation
//! tree walker's. [`walk_answers`](super::walk_answers) holds their answers.

use std::num::{NonZeroU8, NonZeroU16};

use serde::{Deserialize, Serialize};
use verbatim_names_ids::NamesIds;
use verbatim_rule_types::{ChildCount, MOST_CONTROLS_SEEN};

use super::batch::{Known, Subject};
use super::ids::{NamesIds, SeenRef, names_no_ids};
use super::matcher::Matcher;
use super::properties::ReadSet;
use super::reference::{CoreRef, NodeRef, ReaderNodeRef, ReaderRef, UiaNode};
use super::subject::{Named, Slot};
use super::walk_answers::{PausedTree, PausedUiaTree};

/// Declares a count from 1 to a most, held by one private field: `of`
/// refuses any other as it compiles, and `new`, which decoding calls, as it
/// runs.
macro_rules! bounded {
    ($(
        $(#[$doc:meta])*
        $name:ident($number:ty, $held:ty, $most:literal)
    ),+ $(,)?) => {
        $(
            $(#[$doc])*
            #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
            #[serde(try_from = "u16", into = "u16")]
            pub struct $name($held);

            impl $name {
                /// The most.
                pub const MAX: Self = Self::of::<$most>();

                #[doc = ::core::concat!("`N`, from 1 to ", ::core::stringify!($most), ", checked as it compiles.")]
                #[must_use]
                pub const fn of<const N: $number>() -> Self {
                    const { assert!(N > 0 && N <= $most, "a count out of its bounds") };
                    match <$held>::new(N) {
                        Some(held) => Self(held),
                        None => Self(<$held>::MIN),
                    }
                }

                #[doc = ::core::concat!("`number`, `None` unless it is from 1 to ", ::core::stringify!($most), ".")]
                #[must_use]
                pub const fn new(number: $number) -> Option<Self> {
                    match <$held>::new(number) {
                        Some(held) if number <= $most => Some(Self(held)),
                        Some(_) | None => None,
                    }
                }

                /// The count.
                #[must_use]
                pub fn get(self) -> usize {
                    usize::from(self.0.get())
                }
            }

            impl TryFrom<u16> for $name {
                type Error = &'static str;

                fn try_from(number: u16) -> Result<Self, Self::Error> {
                    let number = <$number>::try_from(number).ok();
                    number.and_then(Self::new).ok_or("a count out of its bounds")
                }
            }

            impl From<$name> for u16 {
                fn from(count: $name) -> Self {
                    Self::from(count.0.get())
                }
            }
        )+
    };
}

bounded! {
    /// The most nodes a walk along one line takes.
    Steps(u8, NonZeroU8, 100),
    /// A level below a subtree's start, whose children are at level 1.
    Depth(u8, NonZeroU8, 100),
    /// The most nodes one request of a subtree's walk reaches. The walk
    /// pauses there, and Core resumes it: it bounds an answer, never a walk.
    Budget(u16, NonZeroU16, 4096),
}

impl Budget {
    /// What tells that a node has more children than `count`: one more.
    #[must_use]
    pub const fn past(count: ChildCount) -> Self {
        const { assert!(MOST_CONTROLS_SEEN <= 4096, "a count out of its bounds") };
        Self(NonZeroU16::MIN.saturating_add(count.get()))
    }
}

/// One step along NVDA's relations, of the five that have a simple form.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StepMove {
    /// `parent`.
    Parent,
    /// `next`.
    Next,
    /// `previous`.
    Previous,
    /// `firstChild`.
    FirstChild,
    /// `lastChild`.
    LastChild,
}

/// A child an object names when asked, NVDA's `activeChild` for an MSAA one:
/// what it answers, which some controls get wrong, so whether it is a child of
/// the object that says so of itself is for the asker to check.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NamedChild {
    /// The one with the focus, by `accFocus`
    /// (`nvda/source/NVDAObjects/IAccessible/__init__.py` 1744 to 1756); not
    /// there for an element, which has no property that names it.
    Focused,
    /// The first one selected, by `accSelection`
    /// (`nvda/source/NVDAObjects/IAccessible/hh.py` 31 to 43), or for an element by
    /// its selection pattern's selected elements, which Core asks for nowhere yet.
    Selected,
}

/// One of NVDA's relations from an object to another.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Relation {
    /// One of the five that have a simple form.
    Move(StepMove),
    /// The child an object names.
    Names(NamedChild),
}

/// The relations from a start to one node, at most [`RawPath::MOST`]; with
/// none it is the start itself.
///
/// ```
/// use verbatim_protocol::peer::walk::{RawPath, Relation, StepMove};
///
/// let _ = RawPath::of([Relation::Move(StepMove::Parent); 10]);
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "Vec<Relation>", into = "Vec<Relation>")]
pub struct RawPath(Vec<Relation>);

impl RawPath {
    /// The most relations.
    pub const MOST: usize = 10;

    /// The path of `relations`, their count checked as it compiles.
    #[must_use]
    pub fn of<const N: usize>(relations: [Relation; N]) -> Self {
        const { assert!(N <= Self::MOST, "a path of more relations than one takes") };
        Self(relations.to_vec())
    }

    /// Its relations, in order.
    #[must_use]
    pub fn relations(&self) -> &[Relation] {
        &self.0
    }
}

impl TryFrom<Vec<Relation>> for RawPath {
    type Error = &'static str;

    fn try_from(relations: Vec<Relation>) -> Result<Self, Self::Error> {
        if relations.len() > Self::MOST {
            return Err("a path of more relations than one takes");
        }
        Ok(Self(relations))
    }
}

impl From<RawPath> for Vec<Relation> {
    fn from(path: RawPath) -> Self {
        path.0
    }
}

/// The nodes one path is walked from in one step, at least one and at most
/// [`Starts::MOST`].
#[derive(Clone, Debug, Serialize, Deserialize, NamesIds)]
#[serde(try_from = "Vec<ReaderNodeRef>", into = "Vec<ReaderNodeRef>")]
pub struct Starts(Vec<ReaderNodeRef>);

impl Starts {
    /// The most nodes: the most that a walk can be told to stop after
    /// ([`Steps::MAX`]). It bounds one step's calls, never a list, whose rest is
    /// another step's: Core splits a longer one, since [`Starts::new`] refuses it.
    pub const MOST: usize = 100;

    /// `starts`, `None` when there are none or too many.
    #[must_use]
    pub fn new(starts: Vec<ReaderNodeRef>) -> Option<Self> {
        (1..=Self::MOST)
            .contains(&starts.len())
            .then_some(Self(starts))
    }

    /// The nodes, in order.
    #[must_use]
    pub fn nodes(&self) -> &[ReaderNodeRef] {
        &self.0
    }
}

impl TryFrom<Vec<ReaderNodeRef>> for Starts {
    type Error = &'static str;

    fn try_from(starts: Vec<ReaderNodeRef>) -> Result<Self, Self::Error> {
        Self::new(starts).ok_or("a path from no start, or from more than one step takes")
    }
}

impl From<Starts> for Vec<ReaderNodeRef> {
    fn from(starts: Starts) -> Self {
        starts.0
    }
}

/// What a walk reads of each node it answers: one set always, then each set
/// whose matcher the node holds. A property is read at most once of a node
/// in a request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(bound(serialize = "R: Slot", deserialize = "R: Slot"))]
pub struct NodeReads<R> {
    /// What is read of every node.
    pub always: ReadSet<R>,
    /// What else is read of a node that holds a matcher.
    pub when: Vec<(Matcher, ReadSet<R>)>,
}

impl<R: Slot> NodeReads<R> {
    /// `set` of every node.
    #[must_use]
    pub const fn always(set: ReadSet<R>) -> Self {
        Self {
            always: set,
            when: Vec::new(),
        }
    }

    /// The same reads of a node of any API.
    #[must_use]
    pub fn widened(&self) -> NodeReads<NodeRef> {
        let when = self.when.iter();
        NodeReads {
            always: self.always.widened(),
            when: when
                .map(|(matcher, set)| (matcher.clone(), set.widened()))
                .collect(),
        }
    }
}

impl<R> NamesIds for NodeReads<R> {
    fn names_ids(&mut self, _seen: &mut SeenRef<'_>) {}
}

/// Where a walk along one line ends before its tree does.
#[derive(Debug, Default, Serialize, Deserialize, NamesIds)]
pub struct WalkStop {
    /// The nodes Core knows, at the first of which it ends without
    /// answering it, compared by NVDA's equality.
    pub before: Vec<Known>,
    /// What a node holds for the walk to end at it, answering it.
    pub at: Option<Matcher>,
    /// The most nodes answered.
    pub most: Option<Steps>,
}

/// The node at the end of a path from a start, whose hops are read nothing
/// of.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub enum PathFrom {
    /// Along NVDA's relations.
    Raw {
        /// Where the path starts.
        start: Subject<NodeRef>,
        /// Its relations.
        path: RawPath,
        /// What is read of the node it reaches.
        reads: NodeReads<NodeRef>,
    },
    /// The same path along NVDA's relations from each of several nodes, with an
    /// answer for each, so that a list's items asked for one relation are one
    /// step. Core asks for this path nowhere yet.
    Each {
        /// Where the path starts, each time.
        starts: Starts,
        /// Its relations.
        path: RawPath,
        /// What is read of each node it reaches.
        reads: NodeReads<NodeRef>,
    },
}

impl PathFrom {
    /// What its one start names, `None` for a path from each of several nodes,
    /// none of which is an earlier step's answer or a window to read as NVDA's
    /// plain `Window`.
    #[must_use]
    pub fn start(&self) -> Option<Named<'_>> {
        match self {
            Self::Raw { start, .. } => Some(start.named()),
            Self::Each { .. } => None,
        }
    }
}

/// The elements a UI Automation element's controller-for relation names.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub struct UiaControllerFor {
    /// The element.
    pub start: Subject<CoreRef<UiaNode>>,
    /// What is read of each.
    pub reads: NodeReads<CoreRef<UiaNode>>,
}

/// Which relation a walk up goes by.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UpBy {
    /// `parent`.
    Parent,
    /// `container`, which NVDA's focus ancestry goes by (`api.py` 109 to
    /// 147): the group box a window is in, for the window's own MSAA object
    /// (`NVDAObjects/IAccessible/__init__.py` 2336 to 2341), and the parent of
    /// every other object, and of a window in none.
    Container,
    /// `parent`, and past the edge of the start's program by window to the top,
    /// where the others end at the edge: each window there is answered as NVDA's
    /// plain `Window`, from what Windows holds of it, with no call into the program
    /// that shows it. UI Automation may ask that program itself for the parent of an
    /// element below the edge. A plain window's states say in this walk alone
    /// whether it has the keyboard focus on its own thread, as the window's object
    /// would, which this walk does not ask.
    ///
    /// It does not always reach the top: one that starts at or meets a hung window
    /// below the edge ends
    /// [`PlainFrom`](super::walk_answers::CrossingWalkEnd::PlainFrom) it, and a step
    /// up that has no answer ends it
    /// [`ParentFailed`](super::walk_answers::CrossingWalkEnd::ParentFailed). Both
    /// mean that what is above cannot be read, not that there is no such ancestor.
    /// Core asks for this walk nowhere yet.
    ParentPastEdge,
}

/// A start's ancestors, nearest first.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub enum Ancestors {
    /// Along NVDA's relations, crossing windows and APIs.
    Raw {
        /// Where the walk starts.
        start: Subject<NodeRef>,
        /// Which relation it goes by.
        up: UpBy,
        /// Whether the start is the first node walked.
        include_start: bool,
        /// Where it ends.
        stop: WalkStop,
        /// What is read of each node.
        reads: NodeReads<NodeRef>,
    },
}

impl Ancestors {
    /// What its start names.
    #[must_use]
    pub fn start(&self) -> Named<'_> {
        match self {
            Self::Raw { start, .. } => start.named(),
        }
    }
}

/// The view of the elements a UI Automation tree walker walks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum UiaWalker {
    /// `RawViewWalker`: every element.
    Raw,
}

/// The order a subtree is walked in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum WalkOrder {
    /// Each node, then what is under it, then its next sibling.
    Depth,
}

/// Where a walk pauses at a node, for Core to judge it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pause {
    /// What the node holds.
    pub at: Matcher,
    /// The least level it is at.
    pub from_depth: Depth,
}

/// A pause from a level below every one its walk reaches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LevelsError;

impl std::fmt::Display for LevelsError {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("a walk pauses only at a level it reaches")
    }
}

impl std::error::Error for LevelsError {}

/// The levels a subtree's walk takes and pauses in: each branch ends at
/// `depth`, and a pause falls at a level no deeper. A walk with no depth
/// ends whole past level 100 ([`StopWhy::TooDeep`](super::walk_answers::StopWhy)).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "LevelsFields", into = "LevelsFields")]
pub struct DepthAndPause {
    depth: Option<Depth>,
    pause: Option<Pause>,
}

#[derive(Serialize, Deserialize)]
struct LevelsFields {
    depth: Option<Depth>,
    pause: Option<Pause>,
}

impl DepthAndPause {
    /// Every level down to `depth`, pausing as `pause` says.
    ///
    /// # Errors
    ///
    /// [`LevelsError`] for a pause from a level past `depth`.
    pub fn new(depth: Option<Depth>, pause: Option<Pause>) -> Result<Self, LevelsError> {
        match (depth, &pause) {
            (Some(depth), Some(pause)) if pause.from_depth > depth => Err(LevelsError),
            (Some(_) | None, Some(_) | None) => Ok(Self { depth, pause }),
        }
    }

    /// Every level down to `depth`, with no pause.
    #[must_use]
    pub const fn down_to(depth: Depth) -> Self {
        Self {
            depth: Some(depth),
            pause: None,
        }
    }

    /// The children alone, pausing at each that holds `pause_at`, if any is asked for.
    #[must_use]
    pub fn one_level(pause_at: Option<Matcher>) -> Self {
        const CHILDREN: Depth = Depth::of::<1>();
        Self {
            depth: Some(CHILDREN),
            pause: pause_at.map(|at| Pause {
                at,
                from_depth: CHILDREN,
            }),
        }
    }

    /// Every level, pausing as `pause` says.
    #[must_use]
    pub const fn pausing(pause: Pause) -> Self {
        Self {
            depth: None,
            pause: Some(pause),
        }
    }

    /// The level each branch ends at.
    #[must_use]
    pub const fn depth(&self) -> Option<Depth> {
        self.depth
    }

    /// Where it pauses.
    #[must_use]
    pub const fn pause(&self) -> Option<&Pause> {
        self.pause.as_ref()
    }
}

impl TryFrom<LevelsFields> for DepthAndPause {
    type Error = LevelsError;

    fn try_from(fields: LevelsFields) -> Result<Self, LevelsError> {
        Self::new(fields.depth, fields.pause)
    }
}

impl From<DepthAndPause> for LevelsFields {
    fn from(levels: DepthAndPause) -> Self {
        Self {
            depth: levels.depth,
            pause: levels.pause,
        }
    }
}

/// The nodes below a start, which is not among them. Its children are always
/// walked, and another node's when it holds `enter`.
///
/// A walker's walk starts at an element alone, not at an MSAA node, and reads
/// nothing of it that only MSAA has.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub enum Subtree {
    /// NVDA's `children`, each in its window's API: MSAA's
    /// `AccessibleChildren`, and UI Automation's control view
    /// (`NVDAObjects/IAccessible/__init__.py` 1372 to 1419,
    /// `NVDAObjects/UIA/__init__.py` 2211 to 2233).
    Raw {
        /// Where the walk starts.
        start: Subject<NodeRef>,
        /// What a node holds for its children to be walked; `None` walks
        /// every node's.
        enter: Option<Matcher>,
        /// How deep it goes, and where it pauses.
        levels: DepthAndPause,
        /// Its order.
        order: WalkOrder,
        /// What is read of each node.
        reads: NodeReads<NodeRef>,
        /// The most nodes before it pauses.
        budget: Budget,
    },
    /// A walker's first child, then its next siblings.
    Uia {
        /// Where the walk starts.
        start: Subject<CoreRef<UiaNode>>,
        /// The walker.
        walker: UiaWalker,
        /// What a node holds for its children to be walked; `None` walks
        /// every node's.
        enter: Option<Matcher>,
        /// How deep it goes, and where it pauses.
        levels: DepthAndPause,
        /// Its order.
        order: WalkOrder,
        /// What is read of each node.
        reads: NodeReads<CoreRef<UiaNode>>,
        /// The most nodes before it pauses.
        budget: Budget,
    },
}

impl Subtree {
    /// What its start names.
    #[must_use]
    pub fn start(&self) -> Named<'_> {
        match self {
            Self::Raw { start, .. } => start.named(),
            Self::Uia { start, .. } => start.named(),
        }
    }
}

/// Declares the content of a [`Resume`] variant for each paused kind.
macro_rules! resumes {
    ($( $(#[$doc:meta])* $name:ident of $paused:ident; )+) => {
        $(
            $(#[$doc])*
            #[derive(Debug, Serialize, Deserialize, NamesIds)]
            pub struct $name {
                paused: ReaderRef<$paused>,
                budget: Budget,
            }

            impl $name {
                /// The walk `paused` names, on for `budget` nodes more: for
                /// Core's typed step alone, which takes the paused reference
                /// by value.
                pub(super) const fn new(paused: ReaderRef<$paused>, budget: Budget) -> Self {
                    Self { paused, budget }
                }

                /// One for a test, which sends steps as they travel.
                #[cfg(any(test, feature = "fixtures"))]
                #[must_use]
                pub const fn fixture(paused: ReaderRef<$paused>, budget: Budget) -> Self {
                    Self::new(paused, budget)
                }

                /// The paused walk.
                #[must_use]
                pub const fn paused(&self) -> &ReaderRef<$paused> {
                    &self.paused
                }

                /// The most nodes before it pauses again.
                #[must_use]
                pub const fn budget(&self) -> Budget {
                    self.budget
                }
            }
        )+
    };
}

resumes! {
    /// A paused [`Subtree::Raw`], resumed. Only
    /// [`step::ResumeTree`](super::step::ResumeTree) and decoding make one.
    ResumeTree of PausedTree;
    /// A paused [`Subtree::Uia`], resumed, made as [`ResumeTree`] is.
    ResumeUiaTree of PausedUiaTree;
}

/// A paused walk, resumed where it paused.
#[derive(Debug, Serialize, Deserialize, NamesIds)]
pub enum Resume {
    /// A [`Subtree::Raw`].
    Tree(ResumeTree),
    /// A [`Subtree::Uia`].
    UiaTree(ResumeUiaTree),
}

names_no_ids!(
    Budget,
    Depth,
    DepthAndPause,
    RawPath,
    Steps,
    UiaWalker,
    UpBy,
    WalkOrder,
);
