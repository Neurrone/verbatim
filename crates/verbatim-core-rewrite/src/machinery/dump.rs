//! The control plane's tree dump: the committed focus's top-level window,
//! walked by its program's outpost and answered in the step the walk's
//! ending arrives (`books/dev/src/reference/crates/verbatim-core-rewrite.md`,
//! "The harness"). It holds no queue entry and no key, and no record of
//! Core's keeps what it read: the walk's ids go with the answer at the end
//! of that step.

use std::marker::PhantomData;

use verbatim_model::{Backend, HANDLING_DEADLINE, NodeDetails, Role, StateSet};
use verbatim_protocol::peer::batch::{
    MAX_DEPTH, MAX_NODES, Malformed, Subject, View, Walk, WindowOf, Windows,
};
use verbatim_protocol::peer::props::Cell as TableCell;
use verbatim_protocol::peer::step::{Descendants, NodePlace, Tree};
use verbatim_protocol::peer::{AppFailure, Asks, NodeWindow, NotRead, property_set, props};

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
/// ([`crate::machinery::failure::OrEmpty`]), a report does not (Dickson,
/// 2026-12-10).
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

/// The dumped tree of `tree`, each node under its parent, a parent the
/// tree's parse found earlier; [`Malformed::Tree`] for a tree with no root,
/// or with a node other than the first with no parent, which a walk that
/// includes its subject never answers.
fn dumped<S: AsDumped>(tree: Tree<S>, locations: bool) -> Result<Dumped, Malformed> {
    let truncated = !tree.complete;
    let mut nodes: Vec<(DumpedNode, Option<usize>)> = Vec::with_capacity(tree.nodes.len());
    for branch in tree.nodes {
        let parent = branch.parent.map(NodePlace::get);
        // The node's id is dropped here, with the answer's other ids.
        nodes.push((branch.node.read.node(), parent));
    }
    // The last node joins its parent first, so that each parent takes its
    // children whole and in order; a parent comes before its children, so
    // it is still in the list. Only the first, the root, has none.
    while nodes.len() > 1 {
        let Some((node, Some(parent))) = nodes.pop() else {
            return Err(Malformed::Tree);
        };
        let Some((under, _)) = nodes.get_mut(parent) else {
            return Err(Malformed::Tree);
        };
        under.children.insert(0, node);
    }
    let (root, _) = nodes.pop().ok_or(Malformed::Tree)?;
    Ok(Dumped {
        root,
        truncated,
        locations,
    })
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
        let walk = Descendants::<S> {
            subject: Subject::Window {
                which: WindowOf::Handle(window.top_level),
                backend: Backend::Uia,
                visible: false,
            },
            walk: Walk {
                depth: MAX_DEPTH,
                view: View::Raw,
                matcher: None,
                prune: None,
                descend: None,
                include_subject: true,
                limit: MAX_NODES,
                nodes: MAX_NODES,
                windows: Windows::Raw,
            },
            set: PhantomData,
        }
        .prepare()
        .parsed(move |tree| dumped(tree, locations));
        let deliver = move |walked: Result<Dumped, NotRead>| {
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
