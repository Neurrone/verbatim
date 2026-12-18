//! The control plane's tree dump: the committed focus's top-level window,
//! walked by its program's outpost and answered in the step the walk's
//! ending arrives (`books/dev/src/reference/crates/verbatim-core-rewrite.md`,
//! "The harness"). It holds no queue entry and no key, and no record of
//! Core's keeps what it read: the walk's ids go with the answer at the end
//! of that step. Its top-level window is walked through the API Core read
//! the ancestry's outermost entry in that window with, as Core's own reads
//! do, and the windows below it through theirs.

use std::marker::PhantomData;

use verbatim_model::{CellPosition, HANDLING_DEADLINE, Rect, Role, StateSet, TableCounts};
use verbatim_protocol::peer::batch::{Malformed, Subject};
use verbatim_protocol::peer::props::Cell as TableCell;
use verbatim_protocol::peer::step::{Found, NodePlace, Read, Subtree, TreeAnswer, TreeEnd};
use verbatim_protocol::peer::walk::{Budget, Depth, DepthAndPause};
use verbatim_protocol::peer::walk_answers::{PauseWhy, StopWhy};
use verbatim_protocol::peer::{
    AppFailure, Asks, CoreRef, MsaaNodeRef, NodeApi, NodeRef, NodeWindow, NotRead, Plan,
    StepFailed, UiaNode, Unanswered, property_set, props,
};

use super::harness::{Answer, Reply};
use super::links::{Owner, Posed};
use super::reducer::Shared;
use super::thing::{Reader, Thing};
use super::tickets::after;

/// A tree dump's answer.
pub type DumpAnswer = Result<Dumped, DumpFailed>;

/// Why a tree dump has no tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DumpFailed {
    /// No focus is committed.
    NoFocus,
    /// The focus's window has no program Core could read, or no entry of
    /// its ancestry was read through an API whose tree a walk reads.
    NoProgram,
    /// The walk was not answered, or did not run: its outpost refused it,
    /// was not there, did not answer in time or ended, or the window had
    /// gone.
    NotRead(NotRead),
}

/// A dumped tree: its root, and how its walk ended.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dumped {
    /// The root: the top-level window's own node.
    root: DumpedNode,
    /// How the walk ended.
    end: DumpEnd,
}

impl Dumped {
    /// The root: the top-level window's own node.
    #[must_use]
    pub const fn root(&self) -> &DumpedNode {
        &self.root
    }

    /// How the walk ended.
    #[must_use]
    pub const fn end(&self) -> DumpEnd {
        self.end
    }

    /// Its root and how its walk ended, taken apart.
    #[must_use]
    pub fn into_parts(self) -> (DumpedNode, DumpEnd) {
        (self.root, self.end)
    }

    /// A tree of one node, of the API `api`, read from `reads` as a dump
    /// reads it, with its location when `locations`, ended `end`, for a
    /// test of where each field goes; `None` when `reads` is not the dump's
    /// set or `api` is a plain window's.
    #[cfg(any(test, feature = "sim"))]
    #[must_use]
    pub fn fixture(
        reads: verbatim_protocol::peer::PropertyReads,
        api: NodeApi,
        locations: bool,
        end: DumpEnd,
    ) -> Option<Self> {
        use verbatim_protocol::peer::PropertySet as _;
        let root = if locations {
            DumpReadAt::parse(reads).ok()?.node(api)?
        } else {
            DumpRead::parse(reads).ok()?.node(api)?
        };
        Some(Self { root, end })
    }
}

/// How a dump's walk ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DumpEnd {
    /// At the tree's end.
    Whole,
    /// Paused, and let go there.
    Paused(PauseWhy),
    /// Whole before the tree's end.
    Stopped(StopWhy),
}

/// One node of a dumped tree, by the API it was read through, with that
/// API's reads and its children. Each read is kept as read: a value, none,
/// or why the application's call failed, so that a report shows a failed
/// read apart from an empty one; speech empties a failure by NVDA's rule
/// ([`crate::machinery::failure::OrEmpty`]), a report does not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DumpedNode {
    /// A UI Automation element.
    Uia {
        /// What every API reads of it.
        properties: DumpedProperties,
        /// Its cell's read.
        cell: Result<Option<CellPosition>, AppFailure>,
        /// Its table's counts' read.
        table_counts: Result<Option<TableCounts>, AppFailure>,
        /// Its children, in order.
        children: Vec<DumpedNode>,
    },
    /// A plain MSAA object.
    Msaa {
        /// What every API reads of it.
        properties: DumpedProperties,
        /// Its children, in order.
        children: Vec<DumpedNode>,
    },
    /// An `IAccessible2` object, read as MSAA reads it.
    Ia2 {
        /// What every API reads of it.
        properties: DumpedProperties,
        /// Its children, in order.
        children: Vec<DumpedNode>,
    },
}

impl DumpedNode {
    /// Its children, in order.
    #[must_use]
    pub fn children(&self) -> &[Self] {
        match self {
            Self::Uia { children, .. }
            | Self::Msaa { children, .. }
            | Self::Ia2 { children, .. } => children,
        }
    }

    /// What every API reads of it.
    #[must_use]
    pub const fn properties(&self) -> &DumpedProperties {
        match self {
            Self::Uia { properties, .. }
            | Self::Msaa { properties, .. }
            | Self::Ia2 { properties, .. } => properties,
        }
    }

    fn children_mut(&mut self) -> &mut Vec<Self> {
        match self {
            Self::Uia { children, .. }
            | Self::Msaa { children, .. }
            | Self::Ia2 { children, .. } => children,
        }
    }
}

/// What a dump reads of a node of any API.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DumpedProperties {
    /// Its role's read.
    role: Result<Option<Role>, AppFailure>,
    /// Its name's read.
    name: Result<Option<String>, AppFailure>,
    /// Its value's read.
    value: Result<Option<String>, AppFailure>,
    /// Its states' read.
    states: Result<Option<StateSet>, AppFailure>,
    /// Its description's read.
    description: Result<Option<String>, AppFailure>,
    /// Its keyboard shortcut's read.
    keyboard_shortcut: Result<Option<String>, AppFailure>,
    /// Its position in its set's read.
    position_in_set: Result<Option<u32>, AppFailure>,
    /// Its set's size's read.
    set_size: Result<Option<u32>, AppFailure>,
    /// Its level's read.
    level: Result<Option<u32>, AppFailure>,
    /// Its class name's read.
    class_name: Result<Option<String>, AppFailure>,
    /// Its location, when the dump asked for it.
    location: Location,
}

/// A dumped node's reads, taken apart: its role's, name's, value's,
/// states', description's, keyboard shortcut's, position in its set's, set's
/// size's, level's and class name's, and its location.
pub type DumpedParts = (
    Result<Option<Role>, AppFailure>,
    Result<Option<String>, AppFailure>,
    Result<Option<String>, AppFailure>,
    Result<Option<StateSet>, AppFailure>,
    Result<Option<String>, AppFailure>,
    Result<Option<String>, AppFailure>,
    Result<Option<u32>, AppFailure>,
    Result<Option<u32>, AppFailure>,
    Result<Option<u32>, AppFailure>,
    Result<Option<String>, AppFailure>,
    Location,
);

impl DumpedProperties {
    /// Its reads, taken apart in the order [`DumpedParts`] gives. Each field is named, so that a field added does not compile until
    /// the shell writes it to the control protocol.
    pub fn into_parts(self) -> DumpedParts {
        let Self {
            role,
            name,
            value,
            states,
            description,
            keyboard_shortcut,
            position_in_set,
            set_size,
            level,
            class_name,
            location,
        } = self;
        (
            role,
            name,
            value,
            states,
            description,
            keyboard_shortcut,
            position_in_set,
            set_size,
            level,
            class_name,
            location,
        )
    }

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

    /// Its description's read.
    #[must_use]
    pub const fn description(&self) -> &Result<Option<String>, AppFailure> {
        &self.description
    }

    /// Its keyboard shortcut's read.
    #[must_use]
    pub const fn keyboard_shortcut(&self) -> &Result<Option<String>, AppFailure> {
        &self.keyboard_shortcut
    }

    /// Its position in its set's read.
    #[must_use]
    pub const fn position_in_set(&self) -> &Result<Option<u32>, AppFailure> {
        &self.position_in_set
    }

    /// Its set's size's read.
    #[must_use]
    pub const fn set_size(&self) -> &Result<Option<u32>, AppFailure> {
        &self.set_size
    }

    /// Its level's read.
    #[must_use]
    pub const fn level(&self) -> &Result<Option<u32>, AppFailure> {
        &self.level
    }

    /// Its class name's read.
    #[must_use]
    pub const fn class_name(&self) -> &Result<Option<String>, AppFailure> {
        &self.class_name
    }

    /// Its location, when the dump asked for it.
    #[must_use]
    pub const fn location(&self) -> Location {
        self.location
    }
}

/// A node's location, read only when the dump asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Location {
    /// The dump did not ask for it.
    NotAsked,
    /// Its read.
    Read(Result<Option<Rect>, AppFailure>),
}

property_set! {
    /// What a tree dump reads of each node: of a node of each API, those of
    /// these its API reads.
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
    /// The node of the API `api` this read is of; `None` for a plain
    /// window, whose tree no walk reads.
    fn node(self, api: NodeApi) -> Option<DumpedNode>;
}

/// The node of the API `api` that `read` gives, its location `location`.
macro_rules! dumped_node {
    ($read:expr, $api:expr, $location:expr) => {{
        let properties = DumpedProperties {
            role: $read.role().map(Option::<&_>::copied),
            name: $read.name().map(Option::<&_>::cloned),
            value: $read.value().map(Option::<&_>::cloned),
            states: $read.states().map(Option::<&_>::copied),
            description: $read.description().map(Option::<&_>::cloned),
            keyboard_shortcut: $read.keyboard_shortcut().map(Option::<&_>::cloned),
            position_in_set: $read.position_in_set().map(Option::<&_>::copied),
            set_size: $read.set_size().map(Option::<&_>::copied),
            level: $read.level().map(Option::<&_>::copied),
            class_name: $read.class_name().map(Option::<&_>::cloned),
            location: $location,
        };
        let children = Vec::new();
        match $api {
            NodeApi::Uia => Some(DumpedNode::Uia {
                properties,
                cell: $read.cell().map(Option::<&_>::copied),
                table_counts: $read.table_counts().map(Option::<&_>::copied),
                children,
            }),
            NodeApi::Msaa => Some(DumpedNode::Msaa {
                properties,
                children,
            }),
            NodeApi::Ia2 => Some(DumpedNode::Ia2 {
                properties,
                children,
            }),
            NodeApi::Window => None,
        }
    }};
}

impl AsDumped for DumpRead {
    fn node(self, api: NodeApi) -> Option<DumpedNode> {
        dumped_node!(self, api, Location::NotAsked)
    }
}

impl AsDumped for DumpReadAt {
    fn node(self, api: NodeApi) -> Option<DumpedNode> {
        let location = Location::Read(self.rect().map(Option::<&_>::copied));
        dumped_node!(self, api, location)
    }
}

/// The node `found` read.
fn node_of<S: AsDumped>(found: Found<S>) -> Result<DumpedNode, Malformed> {
    let api = NodeApi::of_held(&found.node);
    // The node's id is dropped here, with the answer's other ids.
    found.read.node(api).ok_or(Malformed::Kind)
}

/// The dumped tree of the window `root` and `tree`, the nodes below it, each
/// under its parent, which the tree's parse found earlier. A walk that
/// paused is cut there and let go. A plain window in the walk, which no walk
/// answers, is malformed.
fn dumped<S: AsDumped>(root: Found<S>, tree: TreeAnswer<S>) -> Result<Dumped, Malformed> {
    let end = match tree.end {
        TreeEnd::Done => DumpEnd::Whole,
        TreeEnd::Paused { why, walk: _ } => DumpEnd::Paused(why),
        TreeEnd::Stopped(why) => DumpEnd::Stopped(why),
    };
    let mut root = node_of(root)?;
    let mut nodes: Vec<(DumpedNode, Option<usize>)> = Vec::with_capacity(tree.nodes.len());
    for branch in tree.nodes {
        let parent = branch.parent.map(NodePlace::get);
        nodes.push((node_of(branch.node)?, parent));
    }
    // The last node joins its parent first, so that each parent takes its
    // children whole and in order; a parent comes before its children, so
    // it is still in the list. One with none is the root's.
    while let Some((node, parent)) = nodes.pop() {
        let parent = parent.and_then(|parent| nodes.get_mut(parent));
        let under = parent.map_or(&mut root, |(parent, _)| parent);
        under.children_mut().insert(0, node);
    }
    Ok(Dumped { root, end })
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
        let api = self.core.focus.top_level_api();
        let api = api.filter(|_| !matches!(about.reader, Reader::None | Reader::Plain));
        let Some(api) = api else {
            self.answer_dump(reply, Err(DumpFailed::NoProgram));
            return;
        };
        if locations {
            self.dump_with::<DumpReadAt>(about, &window, api, reply);
        } else {
            self.dump_with::<DumpRead>(about, &window, api, reply);
        }
    }

    fn answer_dump(&mut self, reply: Reply<DumpAnswer>, dump: DumpAnswer) {
        self.effects
            .push(super::reducer::Effect::Answer(Answer::dump(reply, dump)));
    }

    /// Walks the top-level window of `window` from its node of `api`, as
    /// Core's navigation walks: NVDA's children, each window's through the
    /// API Core reads it with.
    fn dump_with<S: AsDumped>(
        &mut self,
        about: Thing,
        window: &NodeWindow,
        api: TopLevelApi,
        reply: Reply<DumpAnswer>,
    ) {
        let handle = window.top_level;
        let top = || -> Subject<NodeRef> {
            match api {
                TopLevelApi::Uia => Subject::<CoreRef<UiaNode>>::window(handle).into(),
                TopLevelApi::Msaa => Subject::<MsaaNodeRef>::window(handle).into(),
            }
        };
        let mut plan = Plan::new();
        let root = plan.add(Read::<S>::of(top()).with_node());
        let tree = plan.add(Subtree::<S> {
            start: top(),
            enter: None,
            levels: DepthAndPause::down_to(Depth::of::<64>()),
            budget: Budget::MAX,
            set: PhantomData,
        });
        let walk = plan.prepare().parsed(move |mut got| {
            let read = got.get(root).and_then(|root| Ok((root, got.get(tree)?)));
            match read {
                Ok((root, tree)) => dumped(root, tree).map(Ok),
                Err(failed) => Ok(Err(failed)),
            }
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
        let trace = self.own_cause().trace();
        self.ask((about.reader, trace), posed, Some(due), Owner::Control);
    }
}

/// The API a dump walks a top-level window's tree through: one whose tree a
/// walk reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::machinery) enum TopLevelApi {
    /// UI Automation.
    Uia,
    /// MSAA, whose reader reads an `IAccessible2` object as one.
    Msaa,
}

impl TopLevelApi {
    /// The API a walk reads a node of `api` through, `None` for a plain
    /// window, whose tree no walk reads.
    pub(in crate::machinery) const fn of(api: NodeApi) -> Option<Self> {
        match api {
            NodeApi::Uia => Some(Self::Uia),
            NodeApi::Msaa | NodeApi::Ia2 => Some(Self::Msaa),
            NodeApi::Window => None,
        }
    }
}
