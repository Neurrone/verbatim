//! The control plane's tree dump: the committed focus's top-level window,
//! walked by its program's outpost and answered in the step the walk's
//! ending arrives (`books/dev/src/reference/crates/verbatim-core-rewrite.md`,
//! "The harness"). It holds no queue entry and no key, and no record of
//! Core's keeps what it read: the walk's ids go with the answer at the end
//! of that step.

use std::marker::PhantomData;

use verbatim_model::{HANDLING_DEADLINE, NodeDetails, Role, StateSet};
use verbatim_protocol::peer::batch::Subject;
use verbatim_protocol::peer::props::Cell as TableCell;
use verbatim_protocol::peer::step::{NodePlace, Read, TreeEnd, UiaSubtree, UiaTreeAnswer};
use verbatim_protocol::peer::walk::{Budget, Depth, DepthAndPause, UiaWalker};
use verbatim_protocol::peer::{
    AppFailure, Asks, CoreRef, NodeWindow, NotRead, Plan, StepFailed, UiaNode, Unanswered,
    property_set, props,
};

use super::failure::OrEmpty as _;
use super::harness::{Answer, Reply};
use super::links::{Owner, Posed};
use super::reducer::{Shared, Traced};
use super::thing::{Reader, Thing};
use super::tickets::after;

/// A tree dump's answer.
pub type DumpAnswer = Result<Dumped, DumpFailed>;

/// Why a tree dump has no tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DumpFailed {
    /// No focus is committed.
    NoFocus,
    /// The focus's window has no program Core could read.
    NoProgram,
    /// The walk was not answered, or did not run: its outpost refused it,
    /// was not there, did not answer in time or ended, or the window had
    /// gone.
    NotRead(NotRead),
}

/// A dumped tree: its root, whether the walk stopped before it visited
/// every node, and whether each node's location was read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dumped {
    root: DumpedNode,
    truncated: bool,
    locations: bool,
}

impl Dumped {
    /// The root: the window's own node.
    #[must_use]
    pub const fn root(&self) -> &DumpedNode {
        &self.root
    }

    /// Whether the walk stopped before it visited every node.
    #[must_use]
    pub const fn truncated(&self) -> bool {
        self.truncated
    }

    /// Whether each node's location was read.
    #[must_use]
    pub const fn locations(&self) -> bool {
        self.locations
    }
}

/// One node of a dumped tree: what was read of it, and its children. Its
/// role, name, value and states each keep their read: a value, none, or
/// why the application's call failed, so that a report shows a failed
/// read apart from an empty one; speech empties a failure by NVDA's rule
/// ([`crate::machinery::failure::OrEmpty`]), a report does not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DumpedNode {
    role: Result<Option<Role>, AppFailure>,
    name: Result<Option<String>, AppFailure>,
    value: Result<Option<String>, AppFailure>,
    states: Result<Option<StateSet>, AppFailure>,
    details: NodeDetails,
    children: Vec<DumpedNode>,
}

impl DumpedNode {
    /// Its role's read.
    #[must_use]
    pub const fn role(&self) -> &Result<Option<Role>, AppFailure> {
        &self.role
    }

    /// Its name's read.
    #[must_use]
    pub const fn name(&self) -> &Result<Option<String>, AppFailure> {
        &self.name
    }

    /// Its value's read.
    #[must_use]
    pub const fn value(&self) -> &Result<Option<String>, AppFailure> {
        &self.value
    }

    /// Its states' read.
    #[must_use]
    pub const fn states(&self) -> &Result<Option<StateSet>, AppFailure> {
        &self.states
    }

    /// Its other facts.
    #[must_use]
    pub const fn details(&self) -> &NodeDetails {
        &self.details
    }

    /// Its children, in order.
    #[must_use]
    pub fn children(&self) -> &[Self] {
        &self.children
    }
}

property_set! {
    /// What a tree dump reads of each node, as the old dump read it.
    pub struct DumpRead, DumpReadFields {
        name: props::Name,
        role: props::Role,
        value: props::Value,
        states: props::States,
        description: props::Description,
        keyboard_shortcut: props::KeyboardShortcut,
        position_in_set: props::PositionInSet,
        set_size: props::SetSize,
        level: props::Level,
        class_name: props::ClassName,
        cell: TableCell,
        table_counts: props::TableCounts,
    }
}

property_set! {
    /// The same, with each node's location.
    pub struct DumpReadAt, DumpReadAtFields {
        name: props::Name,
        role: props::Role,
        value: props::Value,
        states: props::States,
        description: props::Description,
        keyboard_shortcut: props::KeyboardShortcut,
        position_in_set: props::PositionInSet,
        set_size: props::SetSize,
        level: props::Level,
        class_name: props::ClassName,
        cell: TableCell,
        table_counts: props::TableCounts,
        rect: props::Rect,
    }
}

/// What a dump reads of a node, with its location or without.
trait AsDumped: verbatim_protocol::peer::PropertySet + Send + 'static {
    fn node(self) -> DumpedNode;
}

/// The node `read` gives, its location `rect`.
macro_rules! dumped_node {
    ($read:expr, $rect:expr) => {
        DumpedNode {
            role: $read.role().map(Option::<&_>::copied),
            name: $read.name().map(Option::<&_>::cloned),
            value: $read.value().map(Option::<&_>::cloned),
            states: $read.states().map(Option::<&_>::copied),
            details: NodeDetails {
                description: $read.description().or_empty().cloned(),
                keyboard_shortcut: $read.keyboard_shortcut().or_empty().cloned(),
                position_in_set: $read.position_in_set().or_empty().copied(),
                set_size: $read.set_size().or_empty().copied(),
                level: $read.level().or_empty().copied(),
                rect: $rect,
                class_name: $read.class_name().or_empty().cloned(),
                cell: $read.cell().or_empty().copied(),
                table_counts: $read.table_counts().or_empty().copied(),
                ..NodeDetails::default()
            },
            children: Vec::new(),
        }
    };
}

impl AsDumped for DumpRead {
    fn node(self) -> DumpedNode {
        dumped_node!(self, None)
    }
}

impl AsDumped for DumpReadAt {
    fn node(self) -> DumpedNode {
        dumped_node!(self, self.rect().or_empty().copied())
    }
}

/// The dumped tree of the window `root` and `tree`, the nodes below it, each
/// under its parent, which the tree's parse found earlier. A walk that
/// paused is cut there and let go.
fn dumped<S: AsDumped>(root: S, tree: UiaTreeAnswer<S>, locations: bool) -> Dumped {
    let truncated = match tree.end {
        TreeEnd::Done => false,
        TreeEnd::Paused { .. } | TreeEnd::Stopped(_) => true,
    };
    let mut root = root.node();
    let mut nodes: Vec<(DumpedNode, Option<usize>)> = Vec::with_capacity(tree.nodes.len());
    for branch in tree.nodes {
        let parent = branch.parent.map(NodePlace::get);
        // The node's id is dropped here, with the answer's other ids.
        nodes.push((branch.node.read.node(), parent));
    }
    // The last node joins its parent first, so that each parent takes its
    // children whole and in order; a parent comes before its children, so
    // it is still in the list. One with none is the root's.
    while let Some((node, parent)) = nodes.pop() {
        let parent = parent.and_then(|parent| nodes.get_mut(parent));
        let under = parent.map_or(&mut root, |(parent, _)| parent);
        under.children.insert(0, node);
    }
    Dumped {
        root,
        truncated,
        locations,
    }
}

impl Shared {
    /// Asks the committed focus's program for the tree of its top-level
    /// window, read with each node's location when `locations`.
    pub(super) fn dump_tree(&mut self, locations: bool, reply: Reply<DumpAnswer>) {
        let Some(window) = self.core.focus.committed_window() else {
            self.answer_dump(reply, Err(DumpFailed::NoFocus));
            return;
        };
        let about = Thing::from(&window);
        if matches!(about.reader, Reader::None | Reader::Plain) {
            self.answer_dump(reply, Err(DumpFailed::NoProgram));
            return;
        }
        if locations {
            self.dump_with::<DumpReadAt>(about, &window, reply, true);
        } else {
            self.dump_with::<DumpRead>(about, &window, reply, false);
        }
    }

    fn answer_dump(&mut self, reply: Reply<DumpAnswer>, dump: DumpAnswer) {
        self.effects
            .push(super::reducer::Effect::Answer(Answer::dump(reply, dump)));
    }

    fn dump_with<S: AsDumped>(
        &mut self,
        about: Thing,
        window: &NodeWindow,
        reply: Reply<DumpAnswer>,
        locations: bool,
    ) {
        let top = || Subject::<CoreRef<UiaNode>>::window(window.top_level);
        let mut plan = Plan::new();
        let root = plan.add(Read::<S>::of(top()));
        let tree = plan.add(UiaSubtree::<S> {
            start: top(),
            walker: UiaWalker::Raw,
            enter: None,
            levels: DepthAndPause::down_to(Depth::of::<64>()),
            budget: Budget::MAX,
            set: PhantomData,
        });
        let walk = plan.prepare().parsed(move |mut got| {
            let read = got.get(root).and_then(|root| Ok((root, got.get(tree)?)));
            Ok(read.map(|(root, tree)| dumped(root, tree, locations)))
        });
        let deliver = move |walked: Result<Result<Dumped, StepFailed>, Unanswered>| {
            let walked = match walked {
                Ok(walked) => walked.map_err(NotRead::Step),
                Err(why) => Err(NotRead::Unanswered(why)),
            };
            Answer::dump(reply, walked.map_err(DumpFailed::NotRead))
        };
        let number = self.core.mint();
        let drops = self.core.timers.drops();
        let posed = Posed::new(walk, about.window, number, drops, || None, deliver);
        let due = after(self.core.now, HANDLING_DEADLINE);
        self.ask(
            (about.reader, Traced::OutOfTurn),
            posed,
            Some(due),
            Owner::Control,
        );
    }
}
