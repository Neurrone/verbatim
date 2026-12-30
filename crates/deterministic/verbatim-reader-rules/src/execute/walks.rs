//! The walk kinds: a path from
//! a start, a start's ancestors, and the nodes below it, whose walk pauses
//! with its state kept until Core resumes it.

use std::collections::BTreeSet;
use std::vec;

use verbatim_log::{self as log, Category};
use verbatim_model::Role;
use verbatim_model::objects::{MsaaIds, RuntimeId};
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_protocol::peer::batch::{Batch, Done, Missing};
use verbatim_protocol::peer::walk::{
    Ancestors, Budget, Depth, DepthAndPause, NodeReads, PathFrom, Relation, Resume, Subtree,
    UiaControllerFor, UiaWalker, WalkOrder,
};
use verbatim_protocol::peer::walk_answers::{
    PauseWhy, ReaderCrossingWalkAnswer, ReaderCrossingWalkEnd, ReaderNodeAnswer, ReaderPathAnswer,
    ReaderTreeAnswer, ReaderTreeEnd, ReaderUiaTreeAnswer, StopWhy, SubtreeAnswer, TreeNode,
};
use verbatim_protocol::peer::{
    AppFailure, CoreRef, Failure, Id, Matcher, NodeRef, PropertyReads, ReaderNodeRef, ReaderRef,
    UiaNode,
};
use verbatim_windows_calls::api::msaa;
use verbatim_windows_calls::api::uia::TreeStep;

use super::record::{Record, WalkReads};
use super::{Answered, OWN_WINDOW, Segment, UNSUPPORTED, Unanswered, missed};
use crate::arena::{Held, HeldObject, Node};
use crate::node::{Crossing, Finder, Inside, PlainNow, Reached, Relative, Taken, WalkStep, WayUp};
use crate::platform::{
    Apis, Call, CallError, CallErrorExt as _, ChildPlaces, Condition, MsaaObject, Platform,
};
use crate::run::Found;
use crate::values::Object;
use crate::values::WindowsMet;

/// What a relation's call gives: nothing when it fails or its object is
/// gone, logged as `taken`. One that timed out fails the step, since the
/// window answers no later call either, and a refused one stops the run.
fn given<T>(call: Call<T>, taken: &'static str) -> Answered<Option<T>> {
    match call {
        Ok(found) => Ok(Some(found)),
        Err(error) => match error {
            CallError::Refused
            | CallError::Defect
            | CallError::Missed(_)
            | CallError::Failed(AppFailure::TimedOut) => Err(error.into()),
            CallError::Gone(_)
            | CallError::Failed(AppFailure::Unreadable | AppFailure::Code(_)) => {
                error.log_taken(taken);
                Ok(None)
            }
        },
    }
}

impl<P: Apis> Segment<'_, P> {
    /// The node at the end of a path, whose hops are read nothing of.
    pub(super) fn path_from(
        &mut self,
        platform: &mut Platform<P>,
        path: &PathFrom,
        batch: &Batch,
        found: &mut Found,
    ) -> Answered<Done> {
        let PathFrom::Raw {
            start: _,
            path: relations,
            reads,
        } = path;
        let reads = WalkReads::new(reads.clone(), []);
        let missed = |at| Ok(Done::PathFrom(ReaderPathAnswer::Missed { at }));
        let relations = relations.relations();
        // The start is read only when the path goes nowhere.
        let cache = if relations.is_empty() {
            &reads.cache[..]
        } else {
            &OWN_WINDOW
        };
        let reached = self.one_reached(platform, path.start(), cache)?;
        let node = match reached {
            Reached::Fetched(node) => node,
            // A plain window has no relation it reads, the approved
            // difference of `docs/parity/focus-events.md`, "Reads of the
            // focus NVDA makes itself".
            Reached::Plain(..) if !relations.is_empty() => return missed(0),
            reached @ Reached::Plain(..) => {
                let node = self.read(platform, reached, reads.always(), found)?;
                return Ok(Done::PathFrom(ReaderPathAnswer::Node(node)));
            }
            reached @ (Reached::Node(_) | Reached::Window(_)) => {
                let mut node = self.fetch(platform, reached)?;
                if relations.is_empty() {
                    node.refresh(|element| platform.refresh(element, &reads.cache))?;
                }
                node
            }
        };
        let mut crossing = self.crossing(batch.verdicts());
        let mut to = Relative::Node(node);
        let mut last = 0;
        for (at, relation) in (0..).zip(relations) {
            let (crossing, cache) = (&mut crossing, &reads.cache[..]);
            let mut finder = self.finder(platform);
            let moved = match (&to, relation) {
                (Relative::Node(node), Relation::Move(step)) => {
                    finder.moved(node, *step, crossing, cache)
                }
                (Relative::Node(node), Relation::Names(which)) => {
                    finder.named(node, *which, crossing, cache)
                }
                (Relative::Window(window), Relation::Move(step)) => {
                    finder.window_moved(*window, *step, crossing, cache)
                }
                // NVDA's plain `Window` names no child
                // (`NVDAObjects/__init__.py`, `activeChild`).
                (Relative::Window(_), Relation::Names(_)) => Ok(None),
                (Relative::Msaa(_) | Relative::Unheld(_), _) => break,
            };
            match given(moved, "a path's relation gives no node")?.flatten() {
                Some(next) => (to, last) = (next, at),
                None => return missed(at),
            }
        }
        let node = match to {
            Relative::Node(node) => node,
            Relative::Window(window) => {
                let window = self.finder(platform).plain(window);
                let Some((window, facts)) = given(window, "a path's window has gone")? else {
                    return missed(last);
                };
                let plain = Reached::Plain(window, PlainNow::Read(facts));
                let node = self.read(platform, plain, reads.always(), found)?;
                return Ok(Done::PathFrom(ReaderPathAnswer::Node(node)));
            }
            Relative::Msaa(window) => {
                return Ok(Done::PathFrom(ReaderPathAnswer::Msaa { at: last, window }));
            }
            // An object stands there, so the relation is not missed.
            Relative::Unheld(window) => {
                log::handled!(
                    Category::Uia,
                    ?window,
                    "a path enters a window whose element the listener does not hold: it fails"
                );
                return Err(Unanswered::Failed(Failure::Call(AppFailure::Unreadable)));
            }
        };
        let mut met = WindowsMet::default();
        let node = Taken::Node(node);
        let record = Record::read(platform, &node, &reads, &mut met)?;
        let node = self.answer_record(platform, node, record, &reads, &mut met, found)?;
        Ok(Done::PathFrom(ReaderPathAnswer::Node(node)))
    }

    /// The elements a UI Automation element's controller-for relation names.
    pub(super) fn controller_for(
        &mut self,
        platform: &mut Platform<P>,
        walk: &UiaControllerFor,
        found: &mut Found,
    ) -> Answered<Done> {
        let reads = WalkReads::new(walk.reads.widened(), []);
        let node = self.one(platform, walk.start.named())?;
        let Object::Uia(element) = node.object() else {
            return Err(UNSUPPORTED);
        };
        let named = self.finder(platform).controller_for(element, &reads.cache);
        let named = given(named, "a controller-for relation names nothing")?;
        let mut nodes = Vec::new();
        let mut met = WindowsMet::default();
        for node in named.into_iter().flatten().map(Taken::Node) {
            let record = Record::read(platform, &node, &reads, &mut met)?;
            let node = self.answer_record(platform, node, record, &reads, &mut met, found)?;
            nodes.push(of_uia(node)?);
        }
        Ok(Done::UiaControllerFor(nodes))
    }

    /// A start's ancestors, nearest first.
    pub(super) fn ancestors(
        &mut self,
        platform: &mut Platform<P>,
        walk: &Ancestors,
        batch: &Batch,
        found: &mut Found,
    ) -> Answered<Done> {
        let Ancestors::Raw {
            start: _,
            up,
            include_start,
            stop,
            reads,
        } = walk;
        let reads = WalkReads::new(reads.clone(), &stop.at);
        let cache = if *include_start {
            &reads.cache[..]
        } else {
            &OWN_WINDOW
        };
        let (start, from) = match self.one_reached(platform, walk.start(), cache)? {
            Reached::Fetched(start) => {
                let from = start.window.process;
                (Taken::Node(start), from)
            }
            // A plain window's parents are windows, which Core reads.
            Reached::Plain(window, _) => {
                let mut finder = self.finder(platform);
                let before = finder.until(&stop.before)?;
                let end = finder.plain_end(window.handle, &before)?;
                found.holds = matches!(end, ReaderCrossingWalkEnd::Before(_));
                return Ok(Done::Ancestors(ReaderCrossingWalkAnswer {
                    nodes: Vec::new(),
                    end,
                    probes: Vec::new(),
                }));
            }
            Reached::Node(mut start) => {
                if *include_start {
                    start.refresh(|element| platform.refresh(element, &reads.cache))?;
                }
                let from = start.window.process;
                (Taken::Node(start), from)
            }
            Reached::Window(window) => {
                let from = window.window.process;
                let inside = Inside { from, by: *up };
                (
                    self.finder(platform).client_or_plain(&window, inside)?,
                    from,
                )
            }
        };
        let mut way = WayUp::Inside(Inside { from, by: *up });
        let mut crossing = self.crossing(batch.verdicts());
        let mut before = self.finder(platform).until(&stop.before)?;
        let mut nodes = Vec::new();
        let mut last = start;
        let mut taken = 0;
        let mut windows = WindowsMet::default();
        let end = loop {
            let node = if *include_start && taken == 0 {
                last.clone()
            } else {
                let at = (&last, taken);
                let mut finder = self.finder(platform);
                match finder.step_up(at, &mut way, &mut crossing, &reads.cache)? {
                    WalkStep::Take(node) => node,
                    WalkStep::End(end) => break end,
                }
            };
            if let Some(met) = self.finder(platform).met(&node, &mut before)? {
                found.holds = true;
                break ReaderCrossingWalkEnd::Before(met);
            }
            let mut record = Record::read(platform, &node, &reads, &mut windows)?;
            let matched = match &stop.at {
                Some(at) => record.holds(platform, &node, at, &mut windows)?,
                None => false,
            };
            last = node.clone();
            let answered =
                self.answer_record(platform, node, record, &reads, &mut windows, found)?;
            crossing.role = role_read(&answered.values);
            nodes.push(answered);
            taken = nodes.len();
            if matched {
                break ReaderCrossingWalkEnd::Matched;
            }
            if stop.most.is_some_and(|most| taken >= most.get()) {
                break ReaderCrossingWalkEnd::Most;
            }
        };
        Ok(Done::Ancestors(ReaderCrossingWalkAnswer {
            nodes,
            end,
            probes: crossing.probes,
        }))
    }

    /// The nodes below a start.
    pub(super) fn subtree(
        &mut self,
        platform: &mut Platform<P>,
        walk: &Subtree,
        batch: &Batch,
        found: &mut Found,
    ) -> Answered<SubtreeAnswer> {
        let (tree, enter, levels, reads, budget) = match walk {
            Subtree::Raw {
                start: _,
                enter,
                levels,
                order: WalkOrder::Depth,
                reads,
                budget,
            } => (
                Tree::Children,
                enter.as_ref(),
                levels,
                reads.clone(),
                *budget,
            ),
            Subtree::Uia {
                start: _,
                walker,
                enter,
                levels,
                order: WalkOrder::Depth,
                reads,
                budget,
            } => (
                Tree::Walker(*walker),
                enter.as_ref(),
                levels,
                reads.widened(),
                *budget,
            ),
        };
        let mut walk = match self.one_reached(platform, walk.start(), &OWN_WINDOW)? {
            // A plain window has no child it reads, as for a path.
            Reached::Plain(..) => Box::new(SubtreeWalk::new(tree, enter, levels, reads)),
            reached @ (Reached::Fetched(_) | Reached::Node(_) | Reached::Window(_)) => {
                let start = self.fetch(platform, reached)?;
                let mut walk = Box::new(SubtreeWalk::new(tree, enter, levels, reads));
                if let Some(start) = visited(&mut self.finder(platform), &start) {
                    walk.seen.insert(start);
                }
                walk.open.push(Level::under(start, None));
                walk
            }
        };
        let mut crossing = self.crossing(batch.verdicts());
        let nodes = self.walk_down(platform, &mut walk, budget, &mut crossing, found)?;
        self.answer_part(walk, nodes, crossing)
    }

    /// A paused walk, on from where it paused.
    pub(super) fn resume(
        &mut self,
        platform: &mut Platform<P>,
        resume: &Resume,
        batch: &Batch,
        found: &mut Found,
    ) -> Answered<SubtreeAnswer> {
        let (id, budget, of_walker) = match resume {
            Resume::Tree(tree) => (tree.paused().id(), tree.budget(), false),
            Resume::UiaTree(tree) => (tree.paused().id(), tree.budget(), true),
        };
        let mut walk = self.arena.take_walk(id).map_err(missed)?;
        if matches!(walk.tree, Tree::Walker(_)) != of_walker {
            log::defect!(Category::Uia, ?id, "a resume of another kind of walk");
            return Err(Unanswered::Failed(Failure::Defect));
        }
        let mut crossing = self.crossing(batch.verdicts());
        let nodes = self.walk_down(platform, &mut walk, budget, &mut crossing, found)?;
        self.answer_part(walk, nodes, crossing)
    }

    /// Walks on until `walk`'s end, or until it pauses, with the nodes of
    /// this part and where it ended.
    fn walk_down(
        &mut self,
        platform: &mut Platform<P>,
        walk: &mut SubtreeWalk<P>,
        budget: Budget,
        crossing: &mut Crossing<'_, P>,
        found: &mut Found,
    ) -> Answered<Part> {
        let mut nodes = Vec::new();
        let mut reached = 0_usize;
        let mut met = WindowsMet::default();
        let only = walk.levels.only();
        let end = loop {
            walk.close_read();
            if walk.open.is_empty() {
                break PartEnd::Done;
            }
            if reached >= budget.get() {
                break PartEnd::Paused(PauseWhy::Budget);
            }
            let mut finder = self.finder(platform);
            let left = budget.get().saturating_sub(reached);
            let Some(next) = walk.next_child(&mut finder, left)? else {
                continue;
            };
            reached = reached.saturating_add(1);
            let (child, state, parent) = match next {
                Next::Child(child, parent) => (child, None, parent),
                Next::Tested(child, state, parent) => (Object::Msaa(child), Some(state), parent),
                Next::LeftOut => continue,
            };
            let Some(node) = walk.child(&mut finder, child, crossing)? else {
                continue;
            };
            if walk.has_reached(&mut finder, &node) {
                break PartEnd::Stopped(StopWhy::Repeated);
            }
            if walk.open.len() > Depth::MAX.get() {
                break PartEnd::Stopped(StopWhy::TooDeep);
            }
            let under = node.clone();
            let tested = match state {
                Some(state) => {
                    Record::of_tested(platform, (&node, state), &walk.reads, &mut met).transpose()
                }
                None => None,
            };
            let node = Taken::Node(node);
            let record =
                tested.unwrap_or_else(|| Record::read(platform, &node, &walk.reads, &mut met));
            let Some(mut record) = given(record, "a walk's child gone as it was read")? else {
                continue;
            };
            if let Some(only) = &only
                && !record.holds(platform, &node, only, &mut met)?
            {
                continue;
            }
            let enters = match &walk.enter {
                Some(enter) => record.holds(platform, &node, enter, &mut met)?,
                None => true,
            };
            let pauses = match walk.levels.pause() {
                Some(pause) if walk.open.len() >= pause.from_depth.get() => {
                    record.holds(platform, &node, &pause.at, &mut met)?
                }
                Some(_) => false,
                None => only.is_some(),
            };
            let answered =
                self.answer_record(platform, node, record, &walk.reads, &mut met, found)?;
            nodes.push(TreeNode {
                node: answered,
                parent,
            });
            let place = walk.count()?;
            let deepest = walk.levels.depth().map(Depth::get);
            if enters && deepest.is_none_or(|depth| walk.open.len() < depth) {
                walk.open.push(Level::under(under, Some(place)));
            }
            if pauses {
                break PartEnd::Paused(PauseWhy::Matched);
            }
        };
        Ok(Part { nodes, end })
    }

    /// The answer of one part of `walk`, which is kept when it paused.
    fn answer_part(
        &mut self,
        walk: Box<SubtreeWalk<P>>,
        part: Part,
        crossing: Crossing<'_, P>,
    ) -> Answered<SubtreeAnswer> {
        let Part { nodes, end } = part;
        if let PartEnd::Stopped(why) = end {
            log::handled!(
                Category::Uia,
                ?why,
                "a walk down ends whole, what it read kept"
            );
        }
        let tree = walk.tree;
        let paused = matches!(end, PartEnd::Paused(_)).then(|| self.keep(Held::Walk(walk)));
        Ok(match tree {
            Tree::Children => SubtreeAnswer::Tree(ReaderTreeAnswer {
                nodes,
                probes: crossing.probes,
                end: end.sent(paused)?,
            }),
            Tree::Walker(_) => SubtreeAnswer::Uia(ReaderUiaTreeAnswer {
                nodes: nodes
                    .into_iter()
                    .map(|TreeNode { node, parent }| {
                        of_uia(node).map(|node| TreeNode { node, parent })
                    })
                    .collect::<Answered<_>>()?,
                end: end.sent(paused)?,
            }),
        })
    }

    /// Keeps `node`, with what its record read, for the answer.
    fn answer_record(
        &mut self,
        platform: &mut Platform<P>,
        node: Taken<P>,
        record: Record,
        reads: &WalkReads,
        met: &mut WindowsMet,
        found: &mut Found,
    ) -> Answered<ReaderNodeAnswer<NodeRef>> {
        let values = record.answer(platform, &node, reads, met)?;
        Ok(match node {
            Taken::Node(node) => {
                let window = node.window.clone();
                self.answer_node(HeldObject::Node(node), window, values, found)
            }
            Taken::Plain(window, ..) => self.read_plain(window, values, found),
        })
    }
}

/// The role among `values`, `None` where it was not read or its read failed,
/// which has whoever needs it ask for it.
fn role_read(values: &PropertyReads) -> Option<Role> {
    match values.answer(PropertyId::Role)?.value {
        Ok(Some(PropertyValue::Role(role))) => Some(role),
        Ok(_) | Err(AppFailure::TimedOut | AppFailure::Unreadable | AppFailure::Code(_)) => None,
    }
}

/// `node`, which a UI Automation walk answered, as the element it is.
fn of_uia(node: ReaderNodeAnswer<NodeRef>) -> Answered<ReaderNodeAnswer<CoreRef<UiaNode>>> {
    let ReaderNodeAnswer { node, values } = node;
    match node {
        ReaderNodeRef::Uia(node) => Ok(ReaderNodeAnswer { node, values }),
        ReaderNodeRef::Msaa(_) | ReaderNodeRef::Window(_) => {
            log::defect!(
                Category::Uia,
                ?node,
                "an element's walk answered no element"
            );
            Err(Unanswered::Failed(Failure::Defect))
        }
    }
}

/// What one part of a walk down answers.
struct Part {
    nodes: Vec<TreeNode<NodeRef>>,
    end: PartEnd,
}

/// Where one part of a walk down ended.
#[derive(Clone, Copy)]
enum PartEnd {
    Done,
    Paused(PauseWhy),
    Stopped(StopWhy),
}

impl PartEnd {
    /// It as it is sent, the walk kept as `paused` when it paused.
    fn sent<K>(self, paused: Option<Id>) -> Answered<ReaderTreeEnd<K>> {
        Ok(match self {
            Self::Done => ReaderTreeEnd::Done,
            Self::Paused(why) => ReaderTreeEnd::Paused {
                why,
                walk: ReaderRef::sent(paused.ok_or(Unanswered::NotThere(Missing::Object))?, None),
            },
            Self::Stopped(why) => ReaderTreeEnd::Stopped(why),
        })
    }
}

/// The tree a walk down goes by.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
enum Tree {
    /// NVDA's `children`.
    Children,
    /// A UI Automation walker's.
    Walker(UiaWalker),
}

/// A walk down a tree, which holds everything it goes on by, so that it may
/// wait in its worker between two requests.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
#[serde(bound(
    serialize = "P: crate::saved::SavesObjects",
    deserialize = "P: crate::saved::RestoresObjects"
))]
pub(crate) struct SubtreeWalk<P: Apis> {
    tree: Tree,
    enter: Option<Matcher>,
    levels: DepthAndPause,
    reads: WalkReads,
    /// The nodes whose children are being walked, the start first: a child
    /// of the last is at the level of their count.
    open: Vec<Level<P>>,
    /// The nodes reached that have an identity, by it.
    seen: BTreeSet<Visited>,
    /// How many nodes every part of it has answered.
    answered: u32,
}

/// A node whose children are being walked.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
#[serde(bound(
    serialize = "P: crate::saved::SavesObjects",
    deserialize = "P: crate::saved::RestoresObjects"
))]
struct Level<P: Apis> {
    node: Node<P>,
    /// Its place among the nodes answered, `None` for the start.
    place: Option<u32>,
    children: Children<P>,
}

impl<P: Apis> Level<P> {
    /// `node`, none of its children asked for.
    const fn under(node: Node<P>, place: Option<u32>) -> Self {
        Self {
            node,
            place,
            children: Children::Unasked,
        }
    }
}

/// How far a node's children have been walked.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
#[serde(bound(
    serialize = "P: crate::saved::SavesObjects",
    deserialize = "P: crate::saved::RestoresObjects"
))]
enum Children<P: Apis> {
    /// None asked for.
    Unasked,
    /// An element's, to this one, whose next sibling is asked for next.
    After(P::Element),
    /// An MSAA object's.
    Listed(Listed<P, Object<P>>),
    /// An MSAA object's, none asked yet whether it is the active one that the walk is for.
    Untested(Listed<P, msaa::Reached<P::Object>>),
    /// All of them.
    Walked,
}

/// How many children a walk to the active one asks for at a time: that one is mostly
/// among the first, and each costs a call into some applications.
const UNTESTED_AT_ONCE: usize = 16;

/// The children of an MSAA object still to walk. It is asked for no more of them at a
/// time than the walk may still reach, so that a long list costs no more than is looked
/// at. The places are those that the children have when they are asked for: a list that
/// changes meanwhile is read as it then is.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
#[serde(bound(
    serialize = "P: crate::saved::SavesObjects, T: serde::Serialize",
    deserialize = "P: crate::saved::RestoresObjects, T: serde::de::DeserializeOwned"
))]
struct Listed<P: Apis, T> {
    #[serde(with = "crate::platform::saved_object")]
    of: MsaaObject<P>,
    /// Those it answered.
    #[serde(with = "listed")]
    answered: vec::IntoIter<T>,
    /// Those after them.
    unasked: ChildPlaces,
}

impl<P: Apis, T> Listed<P, T> {
    /// Those of `of` at `unasked`.
    fn new(of: &MsaaObject<P>, unasked: ChildPlaces) -> Self {
        Self {
            of: of.clone(),
            answered: Vec::new().into_iter(),
            unasked,
        }
    }

    fn is_walked(&self) -> bool {
        self.answered.len() == 0 && self.unasked.is_empty()
    }

    /// The next, once `ask` gave those that follow where none is left of those answered.
    fn next(
        &mut self,
        ask: impl FnOnce(&MsaaObject<P>, &mut ChildPlaces) -> Call<Vec<T>>,
    ) -> Call<Option<T>> {
        if self.answered.len() == 0 {
            self.answered = ask(&self.of, &mut self.unasked)?.into_iter();
        }
        Ok(self.answered.next())
    }
}

/// A child that a walk has come to.
enum Next<P: Apis> {
    /// It, with its parent's place.
    Child(Object<P>, Option<u32>),
    /// The same of one that may be the active one the walk is for, by this `accState` or
    /// since it is a window's own object, which tells nothing of itself.
    Tested(MsaaObject<P>, i32, Option<u32>),
    /// One that is not the active one the walk is for.
    LeftOut,
}

/// An MSAA object's children still to walk, saved as a list.
mod listed {
    use std::vec;

    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub(super) fn serialize<T: Serialize, S: Serializer>(
        left: &vec::IntoIter<T>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        left.as_slice().serialize(serializer)
    }

    pub(super) fn deserialize<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<vec::IntoIter<T>, D::Error> {
        Vec::deserialize(deserializer).map(IntoIterator::into_iter)
    }
}

impl<P: Apis> SubtreeWalk<P> {
    fn new(
        tree: Tree,
        enter: Option<&Matcher>,
        levels: &DepthAndPause,
        reads: NodeReads<NodeRef>,
    ) -> Self {
        let pause = levels.pause().map(|pause| &pause.at);
        let only = levels.only();
        Self {
            tree,
            reads: WalkReads::new(reads, enter.into_iter().chain(pause).chain(only.as_ref())),
            enter: enter.cloned(),
            levels: levels.clone(),
            open: Vec::new(),
            seen: BTreeSet::new(),
            answered: 0,
        }
    }

    /// Closes each innermost node known to have no child left.
    fn close_read(&mut self) {
        while let Some(level) = self.open.last() {
            let walked = match &level.children {
                Children::Walked => true,
                Children::Listed(list) => list.is_walked(),
                Children::Untested(list) => list.is_walked(),
                Children::Unasked | Children::After(_) => false,
            };
            if !walked {
                return;
            }
            self.open.pop();
        }
    }

    /// Counts a node answered, with its place among those of every part.
    fn count(&mut self) -> Answered<u32> {
        let place = self.answered;
        let Some(next) = place.checked_add(1) else {
            log::defect!(Category::Uia, "a walk's nodes past `u32`");
            return Err(Unanswered::Failed(Failure::Defect));
        };
        self.answered = next;
        Ok(place)
    }

    /// The next child of the innermost open node as its tree gives it, with
    /// that node's place; `None` when it has no more. The start's own
    /// children not read fail the walk: none was read, or, of an MSAA object's asked for
    /// in parts, the list is not known to its end, and NVDA's one read of it fails whole.
    /// `most` is how many the walk may still reach in this part.
    fn next_child(&mut self, finder: &mut Finder<'_, P>, most: usize) -> Answered<Option<Next<P>>> {
        let only_active = self.levels.only().is_some();
        let alone = self.open.len() == 1;
        let Some(level) = self.open.last_mut() else {
            return Ok(None);
        };
        let view = match self.tree {
            Tree::Children => Condition::Control,
            Tree::Walker(UiaWalker::Raw) => Condition::Raw,
        };
        let cache = &self.reads.cache;
        let asked = std::mem::replace(&mut level.children, Children::Walked);
        let first = matches!(asked, Children::Unasked);
        let read = match (asked, level.node.object()) {
            (Children::Walked, _) => Ok(None),
            (Children::Unasked, Object::Msaa(object)) => {
                let places = finder.platform.child_places(object);
                let Some(places) = of_level(places, alone)? else {
                    return Ok(None);
                };
                level.children = if only_active {
                    Children::Untested(Listed::new(object, places))
                } else {
                    Children::Listed(Listed::new(object, places))
                };
                return self.next_child(finder, most);
            }
            (Children::Untested(mut list), _) => {
                let most = most.min(UNTESTED_AT_ONCE);
                let child = list.next(|of, places| finder.platform.children_at(of, places, most));
                let Some(child) = of_level(child, alone)?.flatten() else {
                    return Ok(None);
                };
                let child = finder.platform.maybe_active_child(&list.of, child);
                level.children = Children::Untested(list);
                let child = given(child, "a walk's child not read: left out")?.flatten();
                return Ok(Some(match child {
                    Some((child, Some(state))) => Next::Tested(child, state, level.place),
                    Some((child, None)) => Next::Child(Object::Msaa(child), level.place),
                    None => Next::LeftOut,
                }));
            }
            (Children::Listed(mut list), _) => {
                let child = list.next(|of, places| {
                    let children = finder.platform.objects_at(of, places, most);
                    children.map(|children| children.into_iter().map(Object::Msaa).collect())
                });
                let Some(child) = of_level(child, alone)?.flatten() else {
                    return Ok(None);
                };
                level.children = Children::Listed(list);
                return Ok(Some(Next::Child(child, level.place)));
            }
            (Children::Unasked, Object::Uia(element)) => {
                finder
                    .platform
                    .walk(element, TreeStep::FirstChild, &view, cache)
            }
            (Children::After(last), _) => finder.platform.walk(&last, TreeStep::Next, &view, cache),
        };
        let Some(child) = of_level(read, first && alone)?.flatten() else {
            return Ok(None);
        };
        level.children = Children::After(child.clone());
        Ok(Some(Next::Child(Object::Uia(child), level.place)))
    }

    /// `object`, a child of the innermost open node, as the walk reaches it,
    /// `None` for one left out: by a walker as it is, and among NVDA's
    /// children in its own window's API, one whose window does not descend
    /// from its parent's left out, as NVDA's `IAccessible._get_children`
    /// leaves it out (`NVDAObjects/IAccessible/__init__.py` 1415 to 1417).
    fn child(
        &self,
        finder: &mut Finder<'_, P>,
        object: Object<P>,
        crossing: &mut Crossing<'_, P>,
    ) -> Answered<Option<Node<P>>> {
        let Some(level) = self.open.last() else {
            return Ok(None);
        };
        let parent = level.node.window.handle;
        let found = match self.tree {
            Tree::Walker(UiaWalker::Raw) => finder.node(object).map(Some),
            Tree::Children => finder.in_its_window(object, parent, crossing, &self.reads.cache),
        };
        let Some(child) = given(found, "a walk's child not read: left out")?.flatten() else {
            return Ok(None);
        };
        let window = child.window.handle;
        if matches!(self.tree, Tree::Children) && !finder.descends(window, parent)? {
            log::debug!(
                Category::Uia,
                ?window,
                ?parent,
                "a walk's child outside its parent's window: left out"
            );
            return Ok(None);
        }
        Ok(Some(child))
    }

    /// Whether the walk has reached `node` already, which ends it: a guard
    /// against a tree that loops,
    /// where NVDA's recursion has none. It makes no call into the
    /// application.
    fn has_reached(&mut self, finder: &mut Finder<'_, P>, node: &Node<P>) -> bool {
        visited(finder, node).is_some_and(|visited| !self.seen.insert(visited))
    }
}

/// What `read` gave of a level's children: one that failed fails the walk where it
/// `is_start`'s, and is none otherwise.
fn of_level<T>(read: Call<T>, is_start: bool) -> Answered<Option<T>> {
    if is_start {
        return Ok(Some(read?));
    }
    given(read, "a walk's children not read")
}

/// What identifies a node a walk down has reached, with no call into its
/// application: a UI Automation element's runtime id, or the event ids an
/// MSAA object was made by. An object reached from another has no ids.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
enum Visited {
    Uia(Vec<i32>),
    Msaa(MsaaIds),
}

/// The identity of `node`, `None` for one with none.
fn visited<P: Apis>(finder: &mut Finder<'_, P>, node: &Node<P>) -> Option<Visited> {
    match node.object() {
        Object::Uia(_) => {
            let key = finder.runtime_id(node.object())?;
            Some(Visited::Uia(RuntimeId::from(key).0))
        }
        Object::Msaa(object) => object.event_ids().map(Visited::Msaa),
    }
}

#[cfg(test)]
mod saved_tests {
    use std::collections::BTreeSet;

    use verbatim_model::objects::{HeldIds, MsaaIds, objid};
    use verbatim_protocol::peer::batch::ReadSet;
    use verbatim_protocol::peer::fixtures::{text, window};
    use verbatim_protocol::peer::walk::{DepthAndPause, NodeReads, UiaWalker};

    use super::{ChildPlaces, Children, Level, Listed, SubtreeWalk, Tree, Visited, WalkReads};
    use crate::arena::Node;
    use crate::platform::MsaaObject;
    use crate::saved::{restore_part, saving};
    use crate::scripted::{Apis, el};
    use crate::values::Object;

    /// A paused walk, kept in its worker's arena between two requests,
    /// with a level of each kind of children, restores to a walk that saves
    /// to the same bytes, its MSAA children still to walk in order.
    #[test]
    fn a_paused_walk_restores_to_the_same_bytes() {
        let level = |name, place, children| Level {
            node: Node::lent(el(name), window(3)),
            place,
            children,
        };
        let held = HeldIds {
            event: None,
            held_child: 0,
        };
        let listed = Listed {
            of: MsaaObject::held(el("list"), held, Vec::new()),
            answered: vec![Object::Uia(el("first")), Object::Uia(el("second"))].into_iter(),
            unasked: ChildPlaces::of(2..5),
        };
        let walk = SubtreeWalk::<Apis> {
            tree: Tree::Walker(UiaWalker::Raw),
            enter: None,
            levels: DepthAndPause::default(),
            reads: WalkReads::new(NodeReads::always(ReadSet::new()), []),
            open: vec![
                level("start", None, Children::After(el("after"))),
                level("listed", Some(1), Children::Listed(listed)),
                level("unasked", Some(2), Children::Unasked),
                level("walked", Some(3), Children::Walked),
            ],
            seen: BTreeSet::from([
                Visited::Uia(vec![42, 1]),
                Visited::Msaa(MsaaIds {
                    window: window(3).handle,
                    object: objid::CLIENT,
                    child: 0,
                }),
            ]),
            answered: 4,
        };
        let saved =
            saving(|serializer| serde::Serialize::serialize(&walk, serializer)).expect("saved");
        let restored: SubtreeWalk<Apis> = restore_part(&saved, |deserializer| {
            serde::Deserialize::deserialize(deserializer)
        })
        .expect("restored");
        let again = saving(|serializer| serde::Serialize::serialize(&restored, serializer))
            .expect("saved again");
        assert_eq!(again, saved);
        assert_eq!(text(&restored), text(&walk));
    }
}
