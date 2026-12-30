//! Core's typed walk kinds: the steps that walk from a start and read the
//! set `S` of each node they answer, and their answers as Core holds them,
//! every place in one checked as it is parsed.

use verbatim_model::WindowHandle;
use verbatim_model::objects::Probe;

use super::batch::{BatchStep, Conditioned, Done, Malformed, Op, Subject};
use super::failure::StepFailed;
use super::matcher::Matcher;
use super::properties::NodeApi;
use super::reference::{CoreRef, Holding, IntoCore as _, NodeRef, ReaderRef, UiaNode};
use super::set::ReadAs;
use super::step::sealed::Sealed;
use super::step::{Found, GivesNodes, Step, asked, asked_of_uia};
use super::subject::Slot;
use super::walk::{
    self, Budget, DepthAndPause, NodeReads, RawPath, Resume, UiaWalker, UpBy, WalkOrder, WalkStop,
};
use super::walk_answers::{
    CrossingWalkEnd, HeardWalkEnd, PauseWhy, PausedTree, PausedUiaTree, ReaderCrossingWalkAnswer,
    ReaderCrossingWalkEnd, ReaderPathAnswer, ReaderTreeEnd, StopWhy, SubtreeAnswer, TreeNode,
    within,
};

/// Declares the steps that start at a subject and read the set `S` of each
/// node, with their answers' parse.
macro_rules! walks {
    ($(
        $(#[$doc:meta])*
        $step:ident from $start:ty { $( $(#[$field_doc:meta])* $field:ident : $type:ty ),* $(,)? }
        sent as $kind:ident($asked:ident) $op:expr,
        keeps $kept:ty: $keeps:expr,
        answers $answer:ty: |$done:ident, $by_kept:ident, $by:ident| $parse:expr
    );+ $(;)?) => {
        $(
            $(#[$doc])*
            #[derive(Debug)]
            pub struct $step<S: ReadAs> {
                /// Where it starts.
                pub start: Subject<$start>,
                $( $(#[$field_doc])* pub $field: $type, )*
                /// The properties of each node.
                pub set: S::Asked,
            }

            impl<S: ReadAs> Sealed for $step<S> {}

            impl<S: ReadAs> GivesNodes for $step<S> {
                type Node = $start;
            }

            impl<S: ReadAs> Step for $step<S> {
                type Answer = $answer;
                type Condition = <walk::$kind as Conditioned>::Condition;
                type Kept = $kept;

                fn kept(&self) -> $kept {
                    let keeps: fn(&Self) -> $kept = $keeps;
                    keeps(self)
                }

                fn op(self, when: Option<Self::Condition>) -> Op {
                    let $asked = self;
                    BatchStep { step: $op, when }.into()
                }

                fn parse(
                    $done: Done,
                    $by_kept: $kept,
                    $by: &mut Holding<'_>,
                ) -> Result<$answer, Malformed> {
                    $parse
                }
            }
        )+
    };
}

walks! {
    /// The node at the end of a path from its start.
    PathFrom from NodeRef {
        /// The relations.
        path: RawPath,
    }
    sent as PathFrom(step) walk::PathFrom::Raw {
        start: step.start,
        path: step.path,
        reads: NodeReads::always(asked::<S>(&step.set)),
    },
    keeps (S::Asked, usize): |step| (step.set.clone(), step.path.relations().len()),
    answers PathAnswer<S>: |done, kept, by| {
        let (set, relations) = kept;
        let Done::PathFrom(answer) = done else {
            return Err(Malformed::Kind);
        };
        match answer {
            ReaderPathAnswer::Node(node) => Found::parse(node, &set, by).map(PathAnswer::Node),
            ReaderPathAnswer::Missed { at } => {
                let at = PathPlace(within(at, relations)?);
                Ok(PathAnswer::Missed { at })
            }
            ReaderPathAnswer::Msaa { at, window } => {
                let at = PathPlace(within(at, relations)?);
                Ok(PathAnswer::Msaa { at, window })
            }
        }
    };

    /// The elements its start's controller-for relation names.
    UiaControllerFor from CoreRef<UiaNode> {}
    sent as UiaControllerFor(step) walk::UiaControllerFor {
        start: step.start,
        reads: NodeReads::always(asked_of_uia::<S, _>(&step.set)),
    },
    keeps S::Asked: |step| step.set.clone(),
    answers Vec<Found<S, CoreRef<UiaNode>>>: |done, set, by| {
        let Done::UiaControllerFor(nodes) = done else {
            return Err(Malformed::Kind);
        };
        nodes.into_iter().map(|node| Found::parse(node, &set, by)).collect()
    };

    /// Its start's ancestors, nearest first.
    Ancestors from NodeRef {
        /// Which relation it goes by.
        up: UpBy,
        /// Whether the start is the first node walked.
        include_start: bool,
        /// Where it ends.
        stop: WalkStop,
    }
    sent as Ancestors(step) walk::Ancestors::Raw {
        start: step.start,
        up: step.up,
        include_start: step.include_start,
        stop: step.stop,
        reads: NodeReads::always(asked::<S>(&step.set)),
    },
    keeps (S::Asked, usize): |step| (step.set.clone(), step.stop.before.len()),
    answers CrossingWalkAnswer<S>: |done, kept, by| {
        let (set, stops) = kept;
        let Done::Ancestors(walked) = done else {
            return Err(Malformed::Kind);
        };
        let end = ReaderCrossingWalkEnd::parsed;
        CrossingWalkAnswer::parse(walked, (&set, stops), end, by)
    };

    /// The [`Ancestors`] by [`UpBy::Container`] of a focus event's element, asked of
    /// the listener, whose walk alone may stop at a window for the outpost to go on
    /// from.
    HeardAncestors from NodeRef {
        /// Where it ends.
        stop: WalkStop,
    }
    sent as Ancestors(step) walk::Ancestors::Raw {
        start: step.start,
        up: UpBy::Container,
        include_start: false,
        stop: step.stop,
        reads: NodeReads::always(asked::<S>(&step.set)),
    },
    keeps (S::Asked, usize): |step| (step.set.clone(), step.stop.before.len()),
    answers CrossingWalkAnswer<S, NodeRef, HeardWalkEnd>: |done, kept, by| {
        let (set, stops) = kept;
        let Done::Ancestors(walked) = done else {
            return Err(Malformed::Kind);
        };
        let end = ReaderCrossingWalkEnd::heard;
        CrossingWalkAnswer::parse(walked, (&set, stops), end, by)
    };

    /// The nodes below its start, by NVDA's children.
    Subtree from NodeRef {
        /// What a node holds for its children to be walked; `None` walks
        /// every node's.
        enter: Option<Matcher>,
        /// How deep it goes, and where it pauses.
        levels: DepthAndPause,
        /// The most nodes before it pauses.
        budget: Budget,
    }
    sent as Subtree(step) walk::Subtree::Raw {
        start: step.start,
        enter: step.enter,
        levels: step.levels,
        order: WalkOrder::Depth,
        reads: NodeReads::always(asked::<S>(&step.set)),
        budget: step.budget,
    },
    keeps S::Asked: |step| step.set.clone(),
    answers TreeAnswer<S>: |done, set, by| {
        let Done::Subtree(SubtreeAnswer::Tree(tree)) = done else {
            return Err(Malformed::Kind);
        };
        TreeAnswer::parse((tree.nodes, tree.end, tree.probes), (&set, 0), by)
    };

    /// The elements below its start, by a UI Automation tree walker.
    UiaSubtree from CoreRef<UiaNode> {
        /// The walker.
        walker: UiaWalker,
        /// What a node holds for its children to be walked; `None` walks
        /// every node's.
        enter: Option<Matcher>,
        /// How deep it goes, and where it pauses.
        levels: DepthAndPause,
        /// The most nodes before it pauses.
        budget: Budget,
    }
    sent as Subtree(step) walk::Subtree::Uia {
        start: step.start,
        walker: step.walker,
        enter: step.enter,
        levels: step.levels,
        order: WalkOrder::Depth,
        reads: NodeReads::always(asked_of_uia::<S, _>(&step.set)),
        budget: step.budget,
    },
    keeps S::Asked: |step| step.set.clone(),
    answers UiaTreeAnswer<S>: |done, set, by| {
        let Done::Subtree(SubtreeAnswer::Uia(tree)) = done else {
            return Err(Malformed::Kind);
        };
        TreeAnswer::parse((tree.nodes, tree.end, Vec::new()), (&set, 0), by)
    };
}

/// Declares the steps that resume a paused walk.
macro_rules! resumes {
    ($(
        $(#[$doc:meta])*
        $step:ident takes $paused:ident as $kind:ident($sent:ident),
        answers $answer:ident from $tree:ident: |$walked:ident| $parts:expr
    );+ $(;)?) => {
        $(
            $(#[$doc])*
            #[derive(Debug)]
            pub struct $step<S: ReadAs> {
                paused: $paused<S>,
                budget: Budget,
            }

            impl<S: ReadAs> $step<S> {
                /// The walk `paused`, on for `budget` nodes more.
                #[must_use]
                pub const fn new(paused: $paused<S>, budget: Budget) -> Self {
                    Self { paused, budget }
                }
            }

            impl<S: ReadAs> Sealed for $step<S> {}

            impl<S: ReadAs> Step for $step<S> {
                type Answer = $answer<S>;
                type Condition = <Resume as Conditioned>::Condition;
                type Kept = (S::Asked, usize);

                fn kept(&self) -> Self::Kept {
                    (self.paused.set.clone(), self.paused.answered)
                }

                fn op(self, when: Option<Self::Condition>) -> Op {
                    let paused = ReaderRef::from(&self.paused.walk);
                    let step = Resume::$kind(walk::$sent::new(paused, self.budget));
                    BatchStep { step, when }.into()
                }

                fn parse(
                    done: Done,
                    (set, answered): Self::Kept,
                    by: &mut Holding<'_>,
                ) -> Result<$answer<S>, Malformed> {
                    match done {
                        Done::Resume(SubtreeAnswer::$tree($walked)) => {
                            TreeAnswer::parse($parts, (&set, answered), by)
                        }
                        _ => Err(Malformed::Kind),
                    }
                }
            }
        )+
    };
}

resumes! {
    /// A paused [`Subtree`], resumed. Its paused reference is used up, so a
    /// walk is not resumed twice, nor one of another kind resumed as it.
    ResumeTree takes PausedTreeRef as Tree(ResumeTree),
    answers TreeAnswer from Tree: |tree| (tree.nodes, tree.end, tree.probes);
    /// A paused [`UiaSubtree`], resumed, its paused reference used up.
    ResumeUiaTree takes PausedUiaTreeRef as UiaTree(ResumeUiaTree),
    answers UiaTreeAnswer from Uia: |tree| (tree.nodes, tree.end, Vec::new());
}

/// A [`PathFrom`]'s answer.
#[derive(Debug)]
pub enum PathAnswer<S> {
    /// The node it reaches.
    Node(Found<S>),
    /// A relation that gave no node.
    Missed {
        /// Its place in the path.
        at: PathPlace,
    },
    /// A relation the listener took into a window read through MSAA, which it
    /// does not read.
    Msaa {
        /// Its place in the path.
        at: PathPlace,
        /// The window.
        window: WindowHandle,
    },
}

/// A place in the path a request gave, as only its answer's parse makes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PathPlace(usize);

impl PathPlace {
    /// The place, counted from 0.
    #[must_use]
    pub const fn get(self) -> usize {
        self.0
    }
}

/// An [`Ancestors`]' answer.
#[derive(Debug)]
pub struct CrossingWalkAnswer<S, N = NodeRef, E = CrossingWalkEnd> {
    /// The nodes, nearest first.
    pub nodes: Vec<Found<S, N>>,
    /// Where the walk ended.
    pub end: E,
    /// The provider probes it made, for Core to write as its verdicts.
    pub probes: Vec<Probe>,
}

impl<S: ReadAs, E> CrossingWalkAnswer<S, NodeRef, E> {
    /// The answer to a request that read `set` and named `stops` nodes to stop before,
    /// its end parsed by `ended`.
    fn parse(
        walked: ReaderCrossingWalkAnswer,
        (set, stops): (&S::Asked, usize),
        ended: fn(ReaderCrossingWalkEnd, usize) -> Result<E, Malformed>,
        by: &mut Holding<'_>,
    ) -> Result<Self, Malformed> {
        let ReaderCrossingWalkAnswer { nodes, end, probes } = walked;
        let end = ended(end, stops)?;
        let nodes = nodes.into_iter().map(|node| Found::parse(node, set, by));
        Ok(Self {
            nodes: nodes.collect::<Result<_, _>>()?,
            end,
            probes,
        })
    }
}

/// What the listener read of an event's element, of set `S`, and of its
/// ancestors, of set `A`. Each has its API in place of its node, since the
/// listener can't watch one.
#[derive(Debug)]
pub struct Heard<S, A> {
    /// The element.
    pub element: Found<S, NodeApi>,
    /// Its ancestors, or why they could not be read.
    pub ancestors: Result<CrossingWalkAnswer<A, NodeApi, HeardWalkEnd>, StepFailed>,
}

impl<S, A> Heard<S, A> {
    /// What was read, without the nodes.
    pub(super) fn of(
        element: Found<S>,
        ancestors: Result<CrossingWalkAnswer<A, NodeRef, HeardWalkEnd>, StepFailed>,
    ) -> Self {
        let without_nodes = |walked: CrossingWalkAnswer<A, NodeRef, HeardWalkEnd>| {
            let nodes = walked.nodes.into_iter();
            CrossingWalkAnswer {
                nodes: nodes.map(Found::without_node).collect(),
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

/// The answer of a subtree's walk that reads the set `S` of nodes of the
/// reference type `N` and pauses as the kind `P`, or of one part of it. A
/// part's nodes follow those of the parts before it.
#[derive(Debug)]
pub struct TreeAnswer<S: ReadAs, N = NodeRef, P = PausedTree> {
    /// The nodes, in the walk's order.
    pub nodes: Vec<Branch<S, N>>,
    /// Where it ended.
    pub end: TreeEnd<S, P>,
    /// The provider probes it made, for Core to write as its verdicts.
    pub probes: Vec<Probe>,
}

/// A [`UiaSubtree`]'s answer.
pub type UiaTreeAnswer<S> = TreeAnswer<S, CoreRef<UiaNode>, PausedUiaTree>;

/// One node of a [`TreeAnswer`].
#[derive(Debug)]
pub struct Branch<S, N = NodeRef> {
    /// The node.
    pub node: Found<S, N>,
    /// The node it lies under; `None` under the start.
    pub parent: Option<NodePlace>,
}

/// The place of a node's parent among the nodes of every part of its walk:
/// an earlier node, as only the answer's parse makes it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NodePlace(usize);

impl NodePlace {
    /// The place, counted from 0.
    #[must_use]
    pub const fn get(self) -> usize {
        self.0
    }
}

/// Where a subtree's walk, or one part of it, ended.
#[derive(Debug)]
pub enum TreeEnd<S: ReadAs, P> {
    /// At the tree's end.
    Done,
    /// Paused, until a resume takes the walk.
    Paused {
        /// Why.
        why: PauseWhy,
        /// The walk.
        walk: PausedRef<S, P>,
    },
    /// Whole, before the tree's end.
    Stopped(StopWhy),
}

/// A paused walk of the kind `P` that reads the set `S`, which the reader
/// keeps until this is resumed or dropped. It has no second copy to resume.
#[derive(Debug)]
pub struct PausedRef<S: ReadAs, P> {
    walk: CoreRef<P>,
    /// How many nodes its parts have answered, which the next part's count
    /// goes on from.
    answered: usize,
    /// What its parts read of each node.
    set: S::Asked,
}

/// A paused [`Subtree`].
pub type PausedTreeRef<S> = PausedRef<S, PausedTree>;

/// A paused [`UiaSubtree`].
pub type PausedUiaTreeRef<S> = PausedRef<S, PausedUiaTree>;

impl<S: ReadAs, N: Slot, P> TreeAnswer<S, N, P> {
    /// The part of a walk that reads `set`, whose earlier parts answered `answered` nodes,
    /// each node's parent checked to come before it.
    fn parse(
        (sent, end, probes): (Vec<TreeNode<N>>, ReaderTreeEnd<P>, Vec<Probe>),
        (set, answered): (&S::Asked, usize),
        by: &mut Holding<'_>,
    ) -> Result<Self, Malformed> {
        let mut nodes = Vec::with_capacity(sent.len());
        for TreeNode { node, parent } in sent {
            let earlier = answered.saturating_add(nodes.len());
            let parent = match parent {
                Some(place) => Some(NodePlace(within(place, earlier)?)),
                None => None,
            };
            nodes.push(Branch {
                node: Found::parse(node, set, by)?,
                parent,
            });
        }
        let answered = answered.saturating_add(nodes.len());
        let end = match end {
            ReaderTreeEnd::Done => TreeEnd::Done,
            ReaderTreeEnd::Paused { why, walk } => TreeEnd::Paused {
                why,
                walk: PausedRef {
                    walk: walk.into_core(by),
                    answered,
                    set: set.clone(),
                },
            },
            ReaderTreeEnd::Stopped(why) => TreeEnd::Stopped(why),
        };
        Ok(Self { nodes, end, probes })
    }
}
