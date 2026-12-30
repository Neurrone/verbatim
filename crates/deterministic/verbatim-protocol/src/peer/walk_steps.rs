//! Core's typed walk kinds: the steps that walk from a start and read the
//! set `S` of each node they answer, and their answers as Core holds them,
//! every place in one checked as it is parsed.

use std::marker::PhantomData;

use verbatim_model::WindowHandle;
use verbatim_model::objects::Probe;

use super::batch::{BatchStep, Conditioned, Done, Malformed, Op, Subject};
use super::failure::{NoAnswer, StepFailed};
use super::matcher::Matcher;
use super::properties::NodeApi;
use super::reference::{CoreRef, Holding, IntoCore as _, NodeRef, ReaderRef, UiaNode};
use super::set::PropertySet;
use super::step::sealed::Sealed;
use super::step::{Found, GivesNodes, Step, asked, asked_of_uia};
use super::subject::Slot;
use super::walk::{
    self, Budget, DepthAndPause, NodeReads, RawPath, Resume, Starts, UiaWalker, UpBy, WalkOrder,
    WalkStop,
};
use super::walk_answers::{
    CrossingWalkEnd, PauseWhy, PausedTree, PausedUiaTree, ReaderCrossingWalkAnswer,
    ReaderPathAnswer, ReaderPathEnd, ReaderTreeEnd, StopWhy, SubtreeAnswer, TreeNode, within,
};

/// Declares the steps that start at a subject and read the set `S` of each
/// node, with their answers' parse.
macro_rules! walks {
    ($(
        $(#[$doc:meta])*
        $step:ident from $start:ty { $( $(#[$field_doc:meta])* $field:ident : $type:ty ),* $(,)? }
        sent as $kind:ident($asked:ident) $op:expr,
        places $places:expr,
        answers $answer:ty: |$done:ident, $count:ident, $by:ident| $parse:expr
    );+ $(;)?) => {
        $(
            $(#[$doc])*
            #[derive(Debug)]
            pub struct $step<S> {
                /// Where it starts.
                pub start: Subject<$start>,
                $( $(#[$field_doc])* pub $field: $type, )*
                /// The properties of each node.
                pub set: PhantomData<fn() -> S>,
            }

            impl<S> Sealed for $step<S> {}

            impl<S: PropertySet> GivesNodes for $step<S> {
                type Node = $start;
            }

            impl<S: PropertySet> Step for $step<S> {
                type Answer = $answer;
                type Condition = <walk::$kind as Conditioned>::Condition;

                fn places(&self) -> usize {
                    let places: fn(&Self) -> usize = $places;
                    places(self)
                }

                fn op(self, when: Option<Self::Condition>) -> Op {
                    let $asked = self;
                    BatchStep { step: $op, when }.into()
                }

                fn parse(
                    $done: Done,
                    $count: usize,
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
        reads: NodeReads::always(asked::<S>()),
    },
    places |step| step.path.relations().len(),
    answers PathAnswer<S>: |done, relations, by| {
        let Done::PathFrom(answer) = done else {
            return Err(Malformed::Kind);
        };
        PathAnswer::parse(answer.alone().ok_or(Malformed::Kind)?, relations, by)
    };

    /// The elements its start's controller-for relation names.
    UiaControllerFor from CoreRef<UiaNode> {}
    sent as UiaControllerFor(step) walk::UiaControllerFor {
        start: step.start,
        reads: NodeReads::always(asked_of_uia::<S, _>()),
    },
    places |_| 0,
    answers Vec<Found<S, CoreRef<UiaNode>>>: |done, _places, by| {
        let Done::UiaControllerFor(nodes) = done else {
            return Err(Malformed::Kind);
        };
        nodes.into_iter().map(|node| Found::parse(node, by)).collect()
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
        reads: NodeReads::always(asked::<S>()),
    },
    places |step| step.stop.before.len(),
    answers CrossingWalkAnswer<S>: |done, stops, by| {
        let Done::Ancestors(walked) = done else {
            return Err(Malformed::Kind);
        };
        CrossingWalkAnswer::parse(walked, stops, by)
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
        reads: NodeReads::always(asked::<S>()),
        budget: step.budget,
    },
    places |_| 0,
    answers TreeAnswer<S>: |done, _places, by| {
        let Done::Subtree(SubtreeAnswer::Tree(tree)) = done else {
            return Err(Malformed::Kind);
        };
        TreeAnswer::parse((tree.nodes, tree.end, tree.probes), 0, by)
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
        reads: NodeReads::always(asked_of_uia::<S, _>()),
        budget: step.budget,
    },
    places |_| 0,
    answers UiaTreeAnswer<S>: |done, _places, by| {
        let Done::Subtree(SubtreeAnswer::Uia(tree)) = done else {
            return Err(Malformed::Kind);
        };
        TreeAnswer::parse((tree.nodes, tree.end, Vec::new()), 0, by)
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
            pub struct $step<S> {
                paused: $paused<S>,
                budget: Budget,
            }

            impl<S> $step<S> {
                /// The walk `paused`, on for `budget` nodes more.
                #[must_use]
                pub const fn new(paused: $paused<S>, budget: Budget) -> Self {
                    Self { paused, budget }
                }
            }

            impl<S> Sealed for $step<S> {}

            impl<S: PropertySet> Step for $step<S> {
                type Answer = $answer<S>;
                type Condition = <Resume as Conditioned>::Condition;

                fn places(&self) -> usize {
                    self.paused.answered
                }

                fn op(self, when: Option<Self::Condition>) -> Op {
                    let paused = ReaderRef::from(&self.paused.walk);
                    let step = Resume::$kind(walk::$sent::new(paused, self.budget));
                    BatchStep { step, when }.into()
                }

                fn parse(
                    done: Done,
                    answered: usize,
                    by: &mut Holding<'_>,
                ) -> Result<$answer<S>, Malformed> {
                    match done {
                        Done::Resume(SubtreeAnswer::$tree($walked)) => {
                            TreeAnswer::parse($parts, answered, by)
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

impl<S: PropertySet> PathAnswer<S> {
    /// The end of a path of `relations` relations.
    fn parse(
        end: ReaderPathEnd<NodeRef>,
        relations: usize,
        by: &mut Holding<'_>,
    ) -> Result<Self, Malformed> {
        Ok(match end {
            ReaderPathEnd::Node(node) => Self::Node(Found::parse(node, by)?),
            ReaderPathEnd::Missed { at } => Self::Missed {
                at: PathPlace(within(at, relations)?),
            },
            ReaderPathEnd::Msaa { at, window } => Self::Msaa {
                at: PathPlace(within(at, relations)?),
                window,
            },
        })
    }
}

/// The nodes at the end of one path from each of several starts, answered in
/// their order, each as [`PathFrom`] is or why its start has no answer. No later
/// step names one of its nodes ([`GivesNodes`]), whose places are not the starts'
/// where a path missed. Core asks for it nowhere yet.
#[derive(Debug)]
pub struct PathFromEach<S> {
    /// Where the path starts, each time.
    pub starts: Starts,
    /// The relations.
    pub path: RawPath,
    /// The properties of each node.
    pub set: PhantomData<fn() -> S>,
}

/// One more than the most relations, by which [`PathFromEach`] keeps both of its
/// counts in its one number of places: the starts by it, and the relations over.
const PATH_PLACES: usize = RawPath::MOST + 1;

impl<S> Sealed for PathFromEach<S> {}

impl<S: PropertySet> Step for PathFromEach<S> {
    type Answer = Vec<Result<PathAnswer<S>, NoAnswer>>;
    type Condition = <walk::PathFrom as Conditioned>::Condition;

    fn places(&self) -> usize {
        let starts = self.starts.nodes().len().saturating_mul(PATH_PLACES);
        starts.saturating_add(self.path.relations().len())
    }

    fn op(self, when: Option<Self::Condition>) -> Op {
        let step = walk::PathFrom::Each {
            starts: self.starts,
            path: self.path,
            reads: NodeReads::always(asked::<S>()),
        };
        BatchStep { step, when }.into()
    }

    fn parse(done: Done, places: usize, by: &mut Holding<'_>) -> Result<Self::Answer, Malformed> {
        let Done::PathFrom(ReaderPathAnswer::Each(ends)) = done else {
            return Err(Malformed::Kind);
        };
        let (starts, relations) = (places / PATH_PLACES, places % PATH_PLACES);
        if ends.len() != starts {
            return Err(Malformed::Walk);
        }
        let ends = ends.into_iter();
        ends.map(|end| match end {
            Ok(end) => PathAnswer::parse(end, relations, by).map(Ok),
            Err(why) => Ok(Err(why)),
        })
        .collect()
    }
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
pub struct CrossingWalkAnswer<S, N = NodeRef> {
    /// The nodes, nearest first.
    pub nodes: Vec<Found<S, N>>,
    /// Where the walk ended.
    pub end: CrossingWalkEnd,
    /// The provider probes it made, for Core to write as its verdicts.
    pub probes: Vec<Probe>,
}

impl<S: PropertySet> CrossingWalkAnswer<S> {
    /// The answer to a request that named `stops` nodes to stop before.
    fn parse(
        walked: ReaderCrossingWalkAnswer,
        stops: usize,
        by: &mut Holding<'_>,
    ) -> Result<Self, Malformed> {
        let ReaderCrossingWalkAnswer { nodes, end, probes } = walked;
        let end = end.parsed(stops)?;
        let nodes = nodes.into_iter().map(|node| Found::parse(node, by));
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
    pub ancestors: Result<CrossingWalkAnswer<A, NodeApi>, StepFailed>,
}

impl<S, A> Heard<S, A> {
    /// What was read, without the nodes.
    pub(super) fn of(
        element: Found<S>,
        ancestors: Result<CrossingWalkAnswer<A>, StepFailed>,
    ) -> Self {
        let without_nodes = |walked: CrossingWalkAnswer<A>| {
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
pub struct TreeAnswer<S, N = NodeRef, P = PausedTree> {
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
pub enum TreeEnd<S, P> {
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
pub struct PausedRef<S, P> {
    walk: CoreRef<P>,
    /// How many nodes its parts have answered, which the next part's count
    /// goes on from.
    answered: usize,
    set: PhantomData<fn() -> S>,
}

/// A paused [`Subtree`].
pub type PausedTreeRef<S> = PausedRef<S, PausedTree>;

/// A paused [`UiaSubtree`].
pub type PausedUiaTreeRef<S> = PausedRef<S, PausedUiaTree>;

impl<S: PropertySet, N: Slot, P> TreeAnswer<S, N, P> {
    /// The part of a walk whose earlier parts answered `answered` nodes,
    /// each node's parent checked to come before it.
    fn parse(
        (sent, end, probes): (Vec<TreeNode<N>>, ReaderTreeEnd<P>, Vec<Probe>),
        answered: usize,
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
                node: Found::parse(node, by)?,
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
                    set: PhantomData,
                },
            },
            ReaderTreeEnd::Stopped(why) => TreeEnd::Stopped(why),
        };
        Ok(Self { nodes, end, probes })
    }
}
