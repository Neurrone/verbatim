//! The focus: Core's one record of the committed focus and the last focus
//! accepted, and the job a UI Automation focus becomes, which judges, reads,
//! commits and then runs the `FocusEntered` and `GainFocus` lists, as NVDA's
//! `executeEvent` and `api.setFocusObject` do (`eventHandler.py` 312 to 429,
//! `api.py` 80 to 194). Features never read, find, watch or keep a focus;
//! their handlers are lent it as an [`On::Focus`], and they keep a late result
//! about it only through [`UnkeptFocus::keep_for`]
//! (`books/dev/src/reference/crates/verbatim-core-rewrite.md`, "The focus").

use std::collections::BTreeMap;
use std::convert::Infallible;
use std::iter;
use std::marker::PhantomData;
use std::num::NonZeroU64;

use verbatim_model::class::by_class;
use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::NoAnswer;
#[cfg(any(test, feature = "sim"))]
use verbatim_model::peer::PropertySet;
use verbatim_model::peer::Tell;
use verbatim_model::peer::batch::{CaretWait, Point, PointOf, StepPlace};
use verbatim_model::peer::batch::{Known, MAX_DEPTH, Subject, WalkEnd, WindowOf};
use verbatim_model::peer::plan::{Prepared, completion, focus_of, of_msaa_event};
use verbatim_model::peer::step::CaretWatch;
use verbatim_model::peer::step::{Ancestors, Found, Read as ReadStep, Step};
use verbatim_model::peer::window::TellWindow;
use verbatim_model::peer::{
    AfterKey, Answers, Asks, Checked, Handle, IdRef, Identity, NoPlace, Node, NotRead, Object,
    PeerGeneration, Plan, Token, Unanswered,
};
use verbatim_model::peer::{NodeWindow, ProcessKey, ProcessRun, ProgramOf, Told};
#[cfg(any(test, feature = "sim"))]
use verbatim_model::peer::{PropertyRead, PropertyReads};
use verbatim_model::peer::{property_set, props};
use verbatim_model::request::{FollowGroup, MsaaIds};
use verbatim_model::{Backend, Role, State, UtteranceId, WindowHandle};

use super::commands::LineNode;
use super::commands::{self, SayAllAtPress};
use super::cx::Cx;
use super::event::{Event, EventElement};
use super::events::{self, Ended, Refocused, Start};
use super::failure::{GaveUp, OrEmpty as _};
use super::links::Each;
use super::queue::{Entry, Running};
use super::reducer::{Decision, NotKept, Shared};
use super::settings::AppName;
use super::speech::Subject as Announced;
use super::text::HeldRange;
use super::thing::{KeptElement, Thing};
use super::tickets::{Awaited, Ticket};
use super::what::{Entered, Gained, On};
use crate::core::{Core, NotSend};
use crate::features::announcement::{Presented, Reported};
use crate::features::behaviours::{self, Behaviours, Composed, Judged, Rules};
use crate::features::{self, ControlRead, FocusRead, FocusSlot};

/// The focus's record: the committed focus's lifecycle, and the last focus
/// accepted.
#[derive(Debug)]
pub struct Focus {
    now: Now,
    accepted: LastAccepted,
    _not_send: NotSend,
}

/// The committed focus's lifecycle.
#[derive(Debug)]
enum Now {
    /// None is committed yet.
    Starting,
    /// One is committed.
    Live(Box<Live>),
    /// Its node's reader ended: what was known of it is kept, its references
    /// dropped.
    Detached(Box<Detached>),
}

/// The committed focus.
#[derive(Debug)]
struct Live {
    /// This commit's number, minted by the commit, never sent.
    generation: FocusGeneration,
    /// The focus, then its ancestors, each with the node its program's
    /// outpost keeps for it; the focus's node is its reach's alone.
    line: Line<Kept>,
    reach: Reach,
    /// The late results begun for this focus, one place each.
    late: BTreeMap<FocusSlot, Ticket>,
}

/// What was known of the committed focus after its node's reader ended: a
/// line that holds no reader's reference.
#[derive(Debug)]
struct Detached {
    generation: FocusGeneration,
    line: Line<()>,
}

/// The focus and its ancestors, nearest first, each ancestor with `N`. A
/// line cannot lack its focus.
#[derive(Debug)]
struct Line<N> {
    focus: LineEntry,
    ancestors: Vec<(LineEntry, N)>,
}

/// An ancestor's node, by which a later walk meets an MSAA ancestor, which
/// has no runtime id, by NVDA's equality (`api.py` 98 to 147).
#[derive(Debug)]
enum Kept {
    /// The program's outpost keeps it as this node.
    Node(IdRef<Node>),
    /// It was read by the listener, which keeps nothing for Core.
    Unkept,
}

/// A line as held, live or detached.
#[derive(Clone, Copy, Debug)]
enum HeldLine<'a> {
    Live(&'a Line<Kept>),
    Detached(&'a Line<()>),
}

/// What was read of one control of the line, its behaviours, and what was
/// said of it. It holds no reader's id, so it outlives the reader that read
/// it.
#[derive(Debug)]
struct LineEntry {
    identity: Option<Identity>,
    window: NodeWindow,
    /// The name of the program serving its window, as of the commit.
    app: AppName,
    read: FocusRead,
    composed: Composed,
    reported: Reported,
}

/// Whether the program's node of the focus was found.
#[derive(Debug)]
enum Reach {
    /// It was, and is watched; the review position in it is `review`.
    Watched {
        node: IdRef<Node>,
        watch: Ticket,
        review: Review,
    },
    /// Its program reports another element focused.
    Unfound,
}

/// What the program's focus read found of the focus a job commits.
#[derive(Debug)]
enum NodeFound {
    /// Its node.
    Node(IdRef<Node>),
    /// No node: its program reports another element focused, or the read
    /// failed.
    Unfound,
    /// No node, since the reader asked ended: the focus is committed
    /// detached, so that the program's new outpost attaches it again.
    ReaderEnded,
}

/// The review position in the committed focus, which is the navigator
/// while the navigator follows the focus and no object navigation is built
/// (`api.py` 189 to 190 and 235 to 291): it belongs to one commit, which
/// starts it `Unset`, as NVDA's `setNavigatorObject(obj, isFocus=True)`
/// drops the review position at every focus (332 to 334). The range's
/// node is the reach's own.
#[derive(Clone, Debug)]
pub enum Review {
    /// None is stored, NVDA's `reviewPosition` of `None`: a press makes one
    /// from the caret, else the start (`review.py` 19 to 38).
    Unset,
    /// This range of the focus's text, boxed so that an unset position
    /// costs the focus's record no room.
    Text {
        /// The range.
        range: Box<HeldRange>,
    },
}

/// Say-all's node: the node of a committed focus without the number of its
/// commit, so that no code judges the focus by it. Only
/// [`FocusNode::keep`] makes one (`xtask`'s sealing check). It is NVDA's
/// `self.reader.obj` (`speech/sayAll.py` 240 to 249), the object say-all
/// reads until it stops, whatever is focused since.
#[derive(Debug)]
pub struct KeptNode {
    node: IdRef<Node>,
}

/// A question about the node a [`KeptNode`] keeps: a plan whose steps name
/// the node through [`KeptPlan::about`]. Made only by [`KeptNode::plan`].
#[derive(Debug)]
pub struct KeptPlan {
    node: IdRef<Node>,
    plan: Plan,
}

/// The last focus accepted: the newest focus a reader read that Core executed
/// (ADR 0003, "Terms").
#[derive(Debug)]
enum LastAccepted {
    None,
    /// A UI Automation element, by the listener's reference to it.
    Element {
        token: IdRef<Token>,
    },
    /// An MSAA object, by its identity as read, `None` when nothing tells
    /// it from another, as nothing repeats it.
    Object {
        identity: Option<Identity>,
    },
}

/// What a commit makes the last focus accepted.
#[derive(Debug)]
enum Accepted {
    /// A UI Automation element.
    Element(IdRef<Token>),
    /// An MSAA object.
    Object(Option<Identity>),
}

/// The committed focus, as the control plane's focus report shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Committed {
    /// None is committed yet.
    None,
    /// One is committed, by this commit's number.
    Live(u64, ReportedLine),
    /// Its reader ended, after this commit.
    Detached(u64, ReportedLine),
}

/// The focus and its ancestors, nearest first, as reported.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReportedLine {
    /// The focus.
    focus: ReportedEntry,
    /// Its ancestors, nearest first.
    ancestors: Vec<ReportedEntry>,
}

/// What was read of one control of the line, as reported.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReportedEntry {
    /// Its role, if read.
    role: Option<Role>,
    /// Its name, if read.
    name: Option<String>,
    /// Its value, if read.
    value: Option<String>,
    /// Its states, if read.
    states: Option<verbatim_model::StateSet>,
    /// Its window.
    window: NodeWindow,
    /// Its program's name, as of the commit.
    app: AppName,
}

impl ReportedLine {
    /// The focus.
    #[must_use]
    pub const fn focus(&self) -> &ReportedEntry {
        &self.focus
    }

    /// Its ancestors, nearest first.
    #[must_use]
    pub fn ancestors(&self) -> &[ReportedEntry] {
        &self.ancestors
    }
}

impl ReportedEntry {
    /// Its role, if read.
    #[must_use]
    pub const fn role(&self) -> Option<Role> {
        self.role
    }

    /// Its name, if read.
    #[must_use]
    pub fn name(&self) -> Option<&str> {
        self.name.as_deref()
    }

    /// Its value, if read.
    #[must_use]
    pub fn value(&self) -> Option<&str> {
        self.value.as_deref()
    }

    /// Its states, if read.
    #[must_use]
    pub const fn states(&self) -> Option<verbatim_model::StateSet> {
        self.states
    }

    /// Its window.
    #[must_use]
    pub const fn window(&self) -> &NodeWindow {
        &self.window
    }

    /// Its program's name, as of the commit.
    #[must_use]
    pub const fn app(&self) -> &AppName {
        &self.app
    }

    fn of(entry: &LineEntry) -> Self {
        Self {
            role: entry.read.role().or_empty().copied(),
            name: entry.read.name().or_empty().cloned(),
            value: entry.read.value().or_empty().cloned(),
            states: entry.read.states().or_empty().copied(),
            window: entry.window.clone(),
            app: entry.app.clone(),
        }
    }
}

/// The number of a commit of the focus.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct FocusGeneration(NonZeroU64);

/// Core's reference to one committed focus's node, with the number of that
/// commit. Only Core makes one, and no question names it but its own.
#[derive(Clone, Debug)]
pub struct FocusNode {
    pub(super) node: IdRef<Node>,
    of: FocusGeneration,
}

/// The committed focus as an event's control, with the number of its commit
/// and its node when found. Only Core makes one.
#[derive(Clone, Debug)]
pub struct FocusHandle {
    of: FocusGeneration,
    node: Option<IdRef<Node>>,
}

/// An ancestor of the committed focus as an event's control: its place in
/// the line of one commit. Only Core makes one.
#[derive(Clone, Copy, Debug)]
pub struct AncestorNode(LineAt);

impl AncestorNode {
    /// Its place in the line: 1 for the nearest ancestor.
    #[cfg(test)]
    pub(crate) const fn place(self) -> usize {
        self.0.place
    }
}

/// An entry of the focus line of one commit: 0 is the focus, then each
/// ancestor, nearest first.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct LineAt {
    of: FocusGeneration,
    place: usize,
}

/// A question about the focus: a plan whose steps name the focus's node
/// through [`FocusPlan::about`]. Made only by [`FocusNode::plan`].
#[derive(Debug)]
pub struct FocusPlan {
    focus: FocusNode,
    plan: Plan,
}

/// A caret key's question about the focus, made only by
/// [`FocusNode::after_key`]: Core writes its watch about the focus's node.
#[derive(Debug)]
pub struct FocusAfterKey {
    focus: FocusNode,
    question: AfterKey,
}

impl Default for Focus {
    fn default() -> Self {
        Self {
            now: Now::Starting,
            accepted: LastAccepted::None,
            _not_send: NotSend::default(),
        }
    }
}

impl Focus {
    /// The committed focus's node, while it is found and its reader runs.
    #[must_use]
    pub fn node(&self) -> Option<FocusNode> {
        match &self.now {
            Now::Live(live) => match &live.reach {
                Reach::Watched { node, .. } => Some(FocusNode {
                    node: node.clone(),
                    of: live.generation,
                }),
                Reach::Unfound => None,
            },
            Now::Starting | Now::Detached(_) => None,
        }
    }

    /// The committed focus's nearest window, also after its reader ended.
    #[must_use]
    pub fn window(&self) -> Option<&NodeWindow> {
        self.line().map(|line| &line.focus().window)
    }

    /// The committed focus as an event's control.
    pub(in crate::machinery) fn handle(&self) -> Option<FocusHandle> {
        let (of, node) = match &self.now {
            Now::Starting => return None,
            Now::Live(live) => match &live.reach {
                Reach::Watched { node, .. } => (live.generation, Some(node.clone())),
                Reach::Unfound => (live.generation, None),
            },
            Now::Detached(detached) => (detached.generation, None),
        };
        Some(FocusHandle { of, node })
    }

    /// Which control an announcement of `focus` is about, while `focus`
    /// names the commit held: NVDA marks only the focus object's speech as
    /// had-focus (`eventHandler.py` 196 to 206).
    pub(in crate::machinery) fn subject(&self, focus: &FocusHandle) -> Option<Announced> {
        if self.held_generation() != Some(focus.of) {
            return None;
        }
        let identity = self.line()?.focus().identity.clone();
        Some(identity.map_or(Announced::Unidentified, Announced::Control))
    }

    /// The focus held, when the commit of `new` keeps its speech though it
    /// leaves the line: an MSAA menu item, with `new` among its ancestors and
    /// an MSAA popup menu, as NVDA's `isMenuItemOfCurrentFocus`
    /// (`eventHandler.py` 244 to 293) keeps a submenu's item announced
    /// before its menu's focus.
    fn menu_item_under(&self, new: &LineEntry) -> Option<Identity> {
        let line = self.line()?;
        let focus = line.focus();
        let item = focus.identity.as_ref()?;
        let menu = new.identity.as_ref()?;
        let is_item =
            focus.read.role().or_empty() == Some(&Role::MenuItem) && item.msaa_ids().is_some();
        let is_menu = new.read.role().or_empty() == Some(&Role::Menu) && menu.msaa_ids().is_some();
        let mut ancestors = line.entries().skip(1);
        let under = ancestors.any(|entry| entry.identity.as_ref().is_some_and(|it| it.is(menu)));
        (is_item && is_menu && under).then(|| item.clone())
    }

    /// The commit held, live or detached.
    pub(in crate::machinery) const fn held_generation(&self) -> Option<FocusGeneration> {
        match &self.now {
            Now::Starting => None,
            Now::Live(live) => Some(live.generation),
            Now::Detached(detached) => Some(detached.generation),
        }
    }

    /// What the committed focus's watch's items wait in the queue as, while
    /// it is watched.
    pub(in crate::machinery) fn watch(&self) -> Option<Awaited> {
        match &self.now {
            Now::Live(live) => match &live.reach {
                Reach::Watched { watch, .. } => Some(watch.of()),
                Reach::Unfound => None,
            },
            Now::Starting | Now::Detached(_) => None,
        }
    }

    /// The line entry `at` names, while its commit is held.
    fn entry(&self, at: LineAt) -> Option<&LineEntry> {
        let line = self.line()?;
        if self.held_generation() != Some(at.of) {
            return None;
        }
        line.entries().nth(at.place)
    }

    /// The same, to change.
    fn entry_mut(&mut self, at: LineAt) -> Option<&mut LineEntry> {
        if self.held_generation() != Some(at.of) {
            return None;
        }
        match &mut self.now {
            Now::Starting => None,
            Now::Live(live) => live.line.entries_mut().nth(at.place),
            Now::Detached(detached) => detached.line.entries_mut().nth(at.place),
        }
    }

    /// What the line entry `at` names is presented as, from what was last
    /// read of it.
    pub(crate) fn presented_at(&self, at: LineAt) -> Option<Presented> {
        self.entry(at).map(LineEntry::presented)
    }

    /// The behaviours of the line entry `at` names, kept since its commit.
    pub(crate) fn behaviours_at(&self, at: LineAt) -> Option<Behaviours> {
        self.entry(at).map(|entry| entry.composed.behaviours())
    }

    /// Each control of the line, the focus then its ancestors, nearest first,
    /// with its behaviours and their facts, also after the focus's reader
    /// ended: what commands are found among as a key is pressed.
    pub(crate) fn line_behaviours(&self) -> Vec<(LineNode, &Composed)> {
        let (Some(focus), Some(line)) = (self.handle(), self.line()) else {
            return Vec::new();
        };
        let of = focus.of;
        let ancestors = (1..).zip(line.entries().skip(1)).map(|(place, entry)| {
            let at = LineAt { of, place };
            (LineNode::Ancestor(AncestorNode(at)), &entry.composed)
        });
        let focus = (LineNode::Focus(focus), &line.focus().composed);
        iter::once(focus).chain(ancestors).collect()
    }

    /// The committed focus's behaviours with their facts, also after its
    /// reader ended.
    #[must_use]
    pub fn composed(&self) -> Option<&Composed> {
        self.line().map(|line| &line.focus().composed)
    }

    /// What was last read of the line entry `at` names, for Core to write a
    /// told change into as it makes the change's event, with its behaviours.
    pub(in crate::machinery) fn read_at_mut(
        &mut self,
        at: LineAt,
    ) -> Option<(&mut FocusRead, Behaviours)> {
        let entry = self.entry_mut(at)?;
        Some((&mut entry.read, entry.composed.behaviours()))
    }

    /// What was last said of the line entry `at` names.
    pub(crate) fn reported(&self, at: LineAt) -> Option<&Reported> {
        self.entry(at).map(|entry| &entry.reported)
    }

    /// The same, for the announcement to write as it speaks.
    pub(crate) fn reported_mut(&mut self, at: LineAt) -> Option<&mut Reported> {
        self.entry_mut(at).map(|entry| &mut entry.reported)
    }

    /// What was read of the committed focus, then of each ancestor, nearest
    /// first, also after its reader ended.
    #[cfg(any(test, feature = "sim"))]
    #[must_use]
    pub fn reads(&self) -> Vec<&FocusRead> {
        let line = self.line().into_iter();
        line.flat_map(HeldLine::entries)
            .map(|entry| &entry.read)
            .collect()
    }

    /// Each line entry's every field, focus first, as the tests compare the
    /// record whole: its identity, window, program, read, behaviours and what
    /// was said of it, the last three as their `Debug` text.
    #[cfg(test)]
    pub(crate) fn line_fields(&self) -> Vec<EntryFields> {
        let line = self.line().into_iter();
        let entries = line.flat_map(HeldLine::entries);
        entries
            .map(|entry| EntryFields {
                identity: entry.identity.as_ref().map(|it| format!("{it:?}")),
                window: entry.window.handle.0,
                app: format!("{:?}", entry.app),
                read: format!("{:?}", entry.read),
                composed: format!("{:?}", entry.composed),
                reported: format!("{:?}", entry.reported),
            })
            .collect()
    }

    /// The last focus accepted's element, by the listener's id for it.
    #[cfg(test)]
    pub(crate) fn accepted_id(&self) -> Option<verbatim_model::peer::Id> {
        match &self.accepted {
            LastAccepted::Element { token } => Some(token.id()),
            LastAccepted::None | LastAccepted::Object { .. } => None,
        }
    }

    /// The last focus accepted's MSAA object, by its identity's text.
    #[cfg(test)]
    pub(crate) fn accepted_object(&self) -> Option<String> {
        match &self.accepted {
            LastAccepted::Object { identity } => Some(format!("{identity:?}")),
            LastAccepted::None | LastAccepted::Element { .. } => None,
        }
    }

    /// The reference each ancestor of a live line holds, nearest first, by
    /// its id: `None` for one the listener read.
    #[cfg(test)]
    pub(crate) fn kept_ids(&self) -> Vec<Option<verbatim_model::peer::Id>> {
        let Now::Live(live) = &self.now else {
            return Vec::new();
        };
        let kept = live.line.ancestors.iter().map(|(_, kept)| match kept {
            Kept::Node(node) => Some(node.id()),
            Kept::Unkept => None,
        });
        kept.collect()
    }

    /// Every id of a reader's object the focus record holds: the last
    /// focus accepted's element, the committed focus's node and each node
    /// kept for an ancestor. Once a replay is quiet these are all Core
    /// needs, so its leak check judges Core's references by them.
    #[cfg(feature = "sim")]
    #[must_use]
    pub fn held_ids(
        &self,
    ) -> std::collections::BTreeSet<(PeerGeneration, verbatim_model::peer::Id)> {
        fn of<K>(held: &IdRef<K>) -> Option<(PeerGeneration, verbatim_model::peer::Id)> {
            Some((held.object()?.of(), held.id()))
        }
        let mut ids = std::collections::BTreeSet::new();
        if let LastAccepted::Element { token } = &self.accepted {
            ids.extend(of(token));
        }
        if let Now::Live(live) = &self.now {
            if let Reach::Watched { node, .. } = &live.reach {
                ids.extend(of(node));
            }
            for (_, kept) in &live.line.ancestors {
                if let Kept::Node(node) = kept {
                    ids.extend(of(node));
                }
            }
        }
        ids
    }

    /// The number of the commit held, live or detached.
    #[cfg(any(test, feature = "sim"))]
    #[must_use]
    pub const fn generation(&self) -> Option<FocusGeneration> {
        self.held_generation()
    }

    /// The committed focus as an event's control, for a replay's test to
    /// speak about it as its announcement does.
    #[cfg(any(test, feature = "sim"))]
    #[must_use]
    pub fn focus_handle(&self) -> Option<FocusHandle> {
        self.handle()
    }

    /// Whether a focus has been committed since Core started, a fact of
    /// its readiness (`docs/design/protocol.md`, change 2).
    #[must_use]
    pub(in crate::machinery) const fn committed(&self) -> bool {
        !matches!(self.now, Now::Starting)
    }

    /// Whether the committed focus's reader ended.
    #[cfg(any(test, feature = "sim"))]
    #[must_use]
    pub const fn detached(&self) -> bool {
        matches!(self.now, Now::Detached(_))
    }

    /// The late results kept for the committed focus, by slot.
    #[cfg(any(test, feature = "sim"))]
    #[must_use]
    pub fn late(&self) -> Vec<FocusSlot> {
        match &self.now {
            Now::Live(live) => live.late.keys().copied().collect(),
            Now::Starting | Now::Detached(_) => Vec::new(),
        }
    }

    /// The reader of the committed focus's node.
    pub(in crate::machinery) fn reader(&self) -> Option<PeerGeneration> {
        let node = self.node()?;
        Some(node.node.object()?.of())
    }

    /// Whether the live line holds a reference of the reader `run`: its
    /// focus's node, or an ancestor's.
    fn holds_of(&self, run: PeerGeneration) -> bool {
        let Now::Live(live) = &self.now else {
            return false;
        };
        let of = |node: &IdRef<Node>| node.object().map(Object::of) == Some(run);
        let focus = match &live.reach {
            Reach::Watched { node, .. } => of(node),
            Reach::Unfound => false,
        };
        let mut ancestors = live.line.ancestors.iter();
        focus
            || ancestors.any(|(_, kept)| match kept {
                Kept::Node(node) => of(node),
                Kept::Unkept => false,
            })
    }

    /// The committed focus's window, whether its reader lives or ended;
    /// `None` before the first commit.
    pub(in crate::machinery) fn committed_window(&self) -> Option<NodeWindow> {
        let held = match &self.now {
            Now::Starting => return None,
            Now::Live(live) => HeldLine::Live(&live.line),
            Now::Detached(detached) => HeldLine::Detached(&detached.line),
        };
        Some(held.focus().window.clone())
    }

    /// The committed focus, as the control plane's focus report shows it.
    #[must_use]
    pub fn report(&self) -> Committed {
        let reported = |held: HeldLine<'_>| ReportedLine {
            focus: ReportedEntry::of(held.focus()),
            // The focus is the line's first entry.
            ancestors: held.entries().skip(1).map(ReportedEntry::of).collect(),
        };
        match &self.now {
            Now::Starting => Committed::None,
            Now::Live(live) => Committed::Live(
                live.generation.0.get(),
                reported(HeldLine::Live(&live.line)),
            ),
            Now::Detached(detached) => Committed::Detached(
                detached.generation.0.get(),
                reported(HeldLine::Detached(&detached.line)),
            ),
        }
    }

    /// The program names of the line held, the focus's first, then each
    /// ancestor's, nearest first: the stack's application layers.
    pub(crate) fn app_names(&self) -> impl Iterator<Item = &AppName> {
        self.line().into_iter().flat_map(HeldLine::names)
    }

    /// The line held, live or detached.
    const fn line(&self) -> Option<HeldLine<'_>> {
        match &self.now {
            Now::Starting => None,
            Now::Live(live) => Some(HeldLine::Live(&live.line)),
            Now::Detached(detached) => Some(HeldLine::Detached(&detached.line)),
        }
    }

    /// The next commit's number.
    fn next(&self) -> FocusGeneration {
        let held = match &self.now {
            Now::Starting => return FocusGeneration(NonZeroU64::MIN),
            Now::Live(live) => live.generation,
            Now::Detached(detached) => detached.generation,
        };
        FocusGeneration(held.0.saturating_add(1))
    }

    /// What the focus job judges a new focus by: the last focus accepted, and
    /// the stopping points of the line held, however it was committed, as
    /// NVDA compares a new focus with whatever ancestors it holds (`api.py`
    /// 98 to 147).
    /// Each entry is given by its runtime id when its identity has one, and
    /// otherwise by the node kept for it, which a walk meets by NVDA's
    /// equality; an entry with neither stops no walk.
    fn held(&self) -> Held {
        let accepted = match &self.accepted {
            LastAccepted::Element { token } => Accept::Element(token.clone()),
            LastAccepted::Object { identity } => Accept::Object(identity.clone()),
            LastAccepted::None => Accept::None,
        };
        let mut known = Vec::new();
        let mut places = Vec::new();
        let mut stop = |place: usize, entry: &LineEntry, node: Option<&IdRef<Node>>| {
            let by_id = entry.identity.as_ref().and_then(Identity::known);
            if let Some(stop) = by_id.or_else(|| node.cloned().map(Known::Node)) {
                known.push(stop);
                places.push(place);
            }
        };
        match &self.now {
            Now::Starting => {}
            Now::Live(live) => {
                let node = match &live.reach {
                    Reach::Watched { node, .. } => Some(node),
                    Reach::Unfound => None,
                };
                stop(0, &live.line.focus, node);
                for (place, (entry, kept)) in (1..).zip(&live.line.ancestors) {
                    let node = match kept {
                        Kept::Node(node) => Some(node),
                        Kept::Unkept => None,
                    };
                    stop(place, entry, node);
                }
            }
            Now::Detached(detached) => {
                stop(0, &detached.line.focus, None);
                for (place, (entry, ())) in (1..).zip(&detached.line.ancestors) {
                    stop(place, entry, None);
                }
            }
        }
        Held {
            accepted,
            known,
            places,
        }
    }

    /// The commit: `focus` replaces the committed focus, its line joined to
    /// the held one at the entry the walk met, the held place `met`. A focus
    /// that is the same object keeps the late results; any other drops them,
    /// and every commit drops the old watch.
    fn commit(&mut self, generation: FocusGeneration, commit: Commit, reach: Reach) -> Lent {
        let Commit {
            focus,
            walked,
            met,
            accepted,
        } = commit;
        let held = std::mem::replace(&mut self.now, Now::Starting);
        let (held, late) = match held {
            Now::Starting => (None, BTreeMap::new()),
            Now::Live(live) => {
                let Live {
                    line, late, reach, ..
                } = *live;
                let same = match (&line.focus.identity, &focus.identity) {
                    (Some(held), Some(new)) => held.is(new),
                    _ => false,
                };
                // The old focus's node, its watch dropped, stays its entry's
                // if the new line keeps it.
                let node = match reach {
                    Reach::Watched { node, .. } => Kept::Node(node),
                    Reach::Unfound => Kept::Unkept,
                };
                let entries = iter::once((line.focus, node)).chain(line.ancestors);
                let late = if same { late } else { BTreeMap::new() };
                (Some(entries.collect::<Vec<_>>()), late)
            }
            Now::Detached(detached) => {
                let line = detached.line;
                let ancestors = line.ancestors.into_iter();
                let entries = iter::once(line.focus).chain(ancestors.map(|(entry, ())| entry));
                let entries = entries.map(|entry| (entry, Kept::Unkept));
                (Some(entries.collect()), BTreeMap::new())
            }
        };
        let entered = walked
            .iter()
            .enumerate()
            .rev()
            .map(|(nearest, (entry, _))| {
                let at = LineAt {
                    of: generation,
                    place: nearest.saturating_add(1),
                };
                let behaviours = entry.composed.behaviours();
                (
                    AncestorNode(at),
                    Entered::new(entry.presented()),
                    behaviours,
                )
            });
        let entered = entered.collect();
        let node = match &reach {
            Reach::Watched { node, .. } => Some(node.clone()),
            Reach::Unfound => None,
        };
        let handle = FocusHandle {
            of: generation,
            node,
        };
        let gained = (
            handle,
            Gained::new(focus.presented()),
            focus.composed.behaviours(),
        );
        let mut ancestors = walked;
        if let (Some(held), Some(met)) = (held, met) {
            ancestors.extend(held.into_iter().skip(met));
        }
        self.now = Now::Live(Box::new(Live {
            generation,
            line: Line { focus, ancestors },
            reach,
            late,
        }));
        match accepted {
            Some(Accepted::Element(token)) => self.accepted = LastAccepted::Element { token },
            Some(Accepted::Object(identity)) => self.accepted = LastAccepted::Object { identity },
            None => {}
        }
        Lent { gained, entered }
    }

    /// Keeps `ticket` in `slot` of the committed focus, if it is the commit
    /// `of`; otherwise gives it back.
    fn keep(&mut self, of: FocusGeneration, slot: FocusSlot, ticket: Ticket) -> Result<(), Ticket> {
        match &mut self.now {
            Now::Live(live) if live.generation == of => {
                live.late.insert(slot, ticket);
                Ok(())
            }
            Now::Live(_) | Now::Starting | Now::Detached(_) => Err(ticket),
        }
    }

    /// The committed focus's node with its review position, read together
    /// from one commit, while the node is found and its reader runs.
    #[must_use]
    pub fn review(&self) -> Option<(FocusNode, Review)> {
        let Now::Live(live) = &self.now else {
            return None;
        };
        match &live.reach {
            Reach::Watched { node, review, .. } => {
                let focus = FocusNode {
                    node: node.clone(),
                    of: live.generation,
                };
                Some((focus, review.clone()))
            }
            Reach::Unfound => None,
        }
    }

    /// Writes `review` as the review position of the committed focus, if
    /// it is the commit `of` and its node was found; otherwise gives it
    /// back.
    fn review_to(&mut self, of: FocusGeneration, review: Review) -> Result<(), Review> {
        match &mut self.now {
            Now::Live(live) if live.generation == of => match &mut live.reach {
                Reach::Watched { review: held, .. } => {
                    *held = review;
                    Ok(())
                }
                Reach::Unfound => Err(review),
            },
            Now::Live(_) | Now::Starting | Now::Detached(_) => Err(review),
        }
    }

    /// The commit held detached, with its focus's window, when that window is
    /// served by `run`.
    fn detached_on(&self, run: ProcessRun) -> Option<(FocusGeneration, NodeWindow)> {
        let Now::Detached(detached) = &self.now else {
            return None;
        };
        let window = &detached.line.focus.window;
        (window.process.key() == Some(ProcessKey::Run(run)))
            .then(|| (detached.generation, window.clone()))
    }

    /// Whether the commit `of` is held detached, and its focus is
    /// `identity`.
    fn detached_is(&self, of: FocusGeneration, identity: Option<&Identity>) -> bool {
        let Now::Detached(detached) = &self.now else {
            return false;
        };
        let held = detached.line.focus.identity.as_ref();
        detached.generation == of
            && matches!((held, identity), (Some(held), Some(read)) if held.is(read))
    }

    /// The detached focus becomes live as the commit `generation`, reached
    /// by `reach`; its ancestors keep no node, its review position starts
    /// unset and it has no late results, as after a detach.
    fn reattach(&mut self, generation: FocusGeneration, reach: Reach) {
        let Now::Detached(detached) = std::mem::replace(&mut self.now, Now::Starting) else {
            return;
        };
        let line = detached.line;
        let ancestors = line.ancestors.into_iter();
        self.now = Now::Live(Box::new(Live {
            generation,
            line: Line {
                focus: line.focus,
                ancestors: ancestors.map(|(entry, ())| (entry, Kept::Unkept)).collect(),
            },
            reach,
            late: BTreeMap::new(),
        }));
    }

    /// The reader `ended` ended: a focus whose line holds a node it kept,
    /// the focus's or an ancestor's, keeps its line, and drops every node,
    /// its watch and its late results. Every reference a live line holds is
    /// of one run of one outpost: a walk never crosses a process, and a
    /// run's end runs in turn before any later run is served.
    pub(in crate::machinery) fn ended(&mut self, ended: PeerGeneration) {
        if self.holds_of(ended) {
            self.detach();
        }
    }

    /// The live focus keeps its line and drops every node, its watch and
    /// its late results.
    fn detach(&mut self) {
        let Now::Live(live) = std::mem::replace(&mut self.now, Now::Starting) else {
            return;
        };
        let Live {
            generation, line, ..
        } = *live;
        let ancestors = line.ancestors.into_iter();
        let unkept = Line {
            focus: line.focus,
            ancestors: ancestors.map(|(entry, _kept)| (entry, ())).collect(),
        };
        self.now = Now::Detached(Box::new(Detached {
            generation,
            line: unkept,
        }));
    }
}

impl<N> Line<N> {
    /// Its entries, the focus first, to change.
    fn entries_mut(&mut self) -> impl Iterator<Item = &mut LineEntry> {
        let ancestors = self.ancestors.iter_mut().map(|(entry, _)| entry);
        iter::once(&mut self.focus).chain(ancestors)
    }
}

impl<'a> HeldLine<'a> {
    /// Its focus.
    const fn focus(self) -> &'a LineEntry {
        match self {
            Self::Live(line) => &line.focus,
            Self::Detached(line) => &line.focus,
        }
    }

    /// Its entries, the focus first, then each ancestor, nearest first.
    fn entries(self) -> Box<dyn Iterator<Item = &'a LineEntry> + 'a> {
        match self {
            Self::Live(line) => {
                let ancestors = line.ancestors.iter().map(|(entry, _)| entry);
                Box::new(iter::once(&line.focus).chain(ancestors))
            }
            Self::Detached(line) => {
                let ancestors = line.ancestors.iter().map(|(entry, ())| entry);
                Box::new(iter::once(&line.focus).chain(ancestors))
            }
        }
    }

    /// Each entry's program's name, the focus's first, then each
    /// ancestor's, nearest first.
    fn names(self) -> impl Iterator<Item = &'a AppName> {
        self.entries().map(|entry| &entry.app)
    }

    /// Whether `control` is its focus or one of its ancestors.
    fn holds(self, control: &Identity) -> bool {
        let mut entries = self.entries();
        entries.any(|entry| entry.identity.as_ref().is_some_and(|it| it.is(control)))
    }
}

impl Unnamed {
    fn of<N>(found: Found<ControlRead, N>) -> Self {
        Self {
            identity: found.identity,
            window: found.window,
            read: found.read,
        }
    }
}

impl LineEntry {
    /// A control read, of the program `app`, with its behaviours chosen, of
    /// which nothing was said yet.
    fn new(unnamed: Unnamed, app: AppName) -> Self {
        let Unnamed {
            identity,
            window,
            read,
        } = unnamed;
        let (read, class) = read.split(identity.as_ref());
        let chosen = behaviours::of(&class, &Rules::loaded());
        Self {
            identity,
            window,
            app,
            read,
            composed: Composed::new(chosen),
            reported: Reported::default(),
        }
    }

    /// What it is presented as.
    fn presented(&self) -> Presented {
        let behaviours = self.composed.behaviours();
        Presented::of(&self.read, Judged::chosen(behaviours), &Rules::loaded())
    }
}

/// A line entry's fields, as [`Focus::line_fields`] gives them.
#[cfg(test)]
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct EntryFields {
    pub(crate) identity: Option<String>,
    pub(crate) window: u64,
    pub(crate) app: String,
    pub(crate) read: String,
    pub(crate) composed: String,
    pub(crate) reported: String,
}

/// What the focus job judges a focus by, read once.
#[derive(Debug)]
struct Held {
    /// The last focus accepted.
    accepted: Accept,
    /// The line's stopping points, for the walk.
    known: Vec<Known>,
    /// The place in the line of the entry each names.
    places: Vec<usize>,
}

/// The last focus accepted, as the repeat tests judge it.
#[derive(Debug)]
enum Accept {
    None,
    Element(IdRef<Token>),
    Object(Option<Identity>),
}

/// Whether a focus told as `tell` is dropped as it arrives, so that it never
/// waits as a focus: a UI Automation focus whose element has no keyboard
/// focus, or is not native, judged once, here (`isNativeUIAElement`,
/// `UIAHandler/__init__.py` 1516 to 1575, judged at 887), or whose reader
/// keeps nothing for its element; and an MSAA focus whose window's class
/// says UI Automation (`IAccessibleHandler/__init__.py` 576 to 582), whose
/// verdict and probe its job judges at its first turn. Each needs no fact
/// of Core's.
pub(in crate::machinery) fn dropped_on_arrival(tell: &Tell) -> bool {
    match tell.kind {
        EventKind::UiaFocus => {
            matches!(tell.object, Told::Followed { .. })
                || unfocused(tell.checked.as_ref())
                || !native(tell)
        }
        EventKind::MsaaFocus => class_backend(&tell.window) == Some(Backend::Uia),
        EventKind::Foreground
        | EventKind::ShellForeground
        | EventKind::MenuStart
        | EventKind::MenuEnd
        | EventKind::PopupStart
        | EventKind::PopupEnd
        | EventKind::SwitchEnd
        | EventKind::DesktopSwitch
        | EventKind::Alert
        | EventKind::NameChange
        | EventKind::ValueChange
        | EventKind::StateChange
        | EventKind::DescriptionChange
        | EventKind::Selection
        | EventKind::SelectionAdd
        | EventKind::SelectionRemove
        | EventKind::SelectionWithin
        | EventKind::Show
        | EventKind::Hide
        | EventKind::Destroy
        | EventKind::SystemCaret
        | EventKind::UiaMenuOpened
        | EventKind::UiaElementSelected
        | EventKind::UiaWindowOpened
        | EventKind::UiaNotification
        | EventKind::UiaProgress
        | EventKind::UiaPropertyChanged
        | EventKind::UiaTextChanged
        | EventKind::UiaTextSelectionChanged
        | EventKind::ConsoleCaret
        | EventKind::ConsoleUpdateRegion
        | EventKind::ConsoleUpdateSimple
        | EventKind::ConsoleUpdateScroll
        | EventKind::ConsoleLayout
        | EventKind::TerminalChanged
        | EventKind::HungWindow => false,
    }
}

/// Whether the element of a UI Automation focus told as `tell` is native,
/// judged as it arrives from the tell alone, as NVDA judges it on its UI
/// Automation thread as it receives the event (`isNativeUIAElement`,
/// `UIAHandler/__init__.py` 1534 to 1541 and 1573 to 1575): its window's
/// class, else the listener's probe of that window, standing or fresh, which
/// it attached at receipt, as NVDA's check consults its cache or probes
/// (`isUIAWindow`, 1368 to 1381). One with no found window, or whose class
/// decides nothing and which carries no probe of it, is not native, as
/// NVDA's check answers "no provider" when its call fails.
// TODO(port): the Office and Internet Explorer exceptions (1550 to 1572),
// which need a read of the element at receipt that the listener's check is
// to gather into `Checked`.
fn native(tell: &Tell) -> bool {
    let Ok(Some(facts)) = &tell.window else {
        return false;
    };
    let api = by_class(&facts.window.class, &facts.root.class).or_else(|| {
        let probe = tell.checked.as_ref()?.probe?;
        let probe = Some(probe).filter(|probe| probe.window == facts.window.handle)?;
        Some(probe.answer.backend())
    });
    api == Some(Backend::Uia)
}

/// The API of an MSAA focus's window `window`, judged once, at the focus
/// job's first turn, and never again in its handling, as NVDA's pump judges
/// it (`IAccessibleHandler/__init__.py` 1019 to 1036, then 737 into 577):
/// the window's class, else the verdict standing then, which every probe
/// told before this turn has written; `None` when neither decides. The
/// verdict read is the job's decision, its own input from then on
/// ([`Cx::decide`]).
fn api_at_first_turn(cx: &Cx, event: &Event<Focused>, window: WindowHandle) -> Option<Backend> {
    class_backend(event.window()).or_else(|| cx.decide(standing_on, &window))
}

/// The verdict on a window that stands now.
#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "`Cx::decide` lends its argument by reference"
)]
fn standing_on(core: &Core, &window: &WindowHandle) -> Option<Backend> {
    core.verdict_on(window)
}

/// The API a told window's class decides, `None` when it decides none or
/// the tell has no window.
fn class_backend(window: &TellWindow) -> Option<Backend> {
    match window {
        Ok(Some(facts)) => by_class(&facts.window.class, &facts.root.class),
        Ok(None) | Err(NoAnswer::Gone | NoAnswer::Failed(_) | NoAnswer::Defect) => None,
    }
}

/// Whether a UI Automation focus told with `checked` names an element with
/// no keyboard focus: NVDA drops one as it arrives, before it is queued
/// (`NVDAObjects/UIA/__init__.py` 1632 to 1636, judged at
/// `UIAHandler/__init__.py` 947), so that `isPendingEvents("gainFocus")`
/// never counts it (`eventHandler.py` 90 to 106). It needs no fact of Core's,
/// so the queue judges it at arrival.
pub(in crate::machinery) fn unfocused(checked: Option<&Checked>) -> bool {
    checked.and_then(|checked| checked.keyboard_focus) == Some(Ok(false))
}

/// Whether a UI Automation focus told with `checked` is dropped: its
/// element has no keyboard focus, or it is the last focus accepted,
/// `accepted`, again. An MSAA last focus never is (`UIAHandler/__init__.py`
/// 902, its `isinstance`).
fn drops(accepted: &Accept, checked: Option<&Checked>) -> bool {
    let repeated = match accepted {
        Accept::Element(token) => checked.and_then(|checked| checked.kept.of(token)),
        Accept::None | Accept::Object(_) => None,
    };
    unfocused(checked) || repeated == Some(Ok(true))
}

/// Whether an MSAA focus whose object was read as `identity` repeats the
/// last focus accepted (`isDuplicateIAccessibleEvent`,
/// `NVDAObjects/IAccessible/__init__.py` 863 to 872, judged at
/// `IAccessibleHandler/__init__.py` 772 to 776): only an MSAA one can.
fn repeats(accepted: &Accept, identity: Option<&Identity>) -> bool {
    match (accepted, identity) {
        (Accept::Object(Some(last)), Some(identity)) => identity.repeats(last),
        _ => false,
    }
}

/// A control of the line as read, before the commit names its program.
struct Unnamed {
    identity: Option<Identity>,
    window: NodeWindow,
    read: ControlRead,
}

/// What a commit writes, besides its node: its entries `Unnamed` as read,
/// then `LineEntry`s once the commit has named each one's program.
struct Commit<E = LineEntry> {
    focus: E,
    /// The ancestors walked, nearest first, each with its node.
    walked: Vec<(E, Kept)>,
    /// The place in the held line of the entry the walk met.
    met: Option<usize>,
    /// The last focus accepted, which a fixture commit and `focus_now`
    /// leave.
    accepted: Option<Accepted>,
}

impl Commit<Unnamed> {
    /// Names each entry's program as its answer read it
    /// (`docs/design/protocol.md`, change 19).
    fn named(self) -> Commit {
        let Self {
            focus,
            walked,
            met,
            accepted,
        } = self;
        let entry = |unnamed: Unnamed| {
            // The window's program, a console window's client, as NVDA
            // names it, not its serving process, which routes requests.
            let app = match &unnamed.window.program {
                ProgramOf::Owner(program) => program.name.clone(),
                ProgramOf::Unreadable | ProgramOf::NotRead => AppName::NotRead,
            };
            LineEntry::new(unnamed, app)
        };
        let walked = walked.into_iter();
        Commit {
            focus: entry(focus),
            walked: walked.map(|(each, kept)| (entry(each), kept)).collect(),
            met,
            accepted,
        }
    }
}

/// What the commit lends the lists, with each control's behaviours.
struct Lent {
    gained: (FocusHandle, Gained, Behaviours),
    /// Outermost first.
    entered: Vec<(AncestorNode, Entered, Behaviours)>,
}

impl Shared {
    /// Commits the focus, `found` as a node or not, with its watch and no
    /// review position, naming each entry's program as its answer read it;
    /// detached once committed when the reader asked for its node ended.
    fn commit_focus(
        &mut self,
        found: NodeFound,
        commit: Commit<Unnamed>,
    ) -> (Lent, Vec<UtteranceId>) {
        let commit = commit.named();
        let generation = self.core.focus.next();
        let ended = matches!(found, NodeFound::ReaderEnded);
        let reach = match found {
            NodeFound::Node(node) => self.reach(generation, node),
            NodeFound::Unfound | NodeFound::ReaderEnded => Reach::Unfound,
        };
        let committed = self.core.commit(generation, commit, reach);
        if ended {
            self.core.focus.detach();
        }
        committed
    }

    /// The focus of the commit `generation`, found as `node`, watched.
    fn reach(&mut self, generation: FocusGeneration, node: IdRef<Node>) -> Reach {
        let handle = FocusHandle {
            of: generation,
            node: Some(node.clone()),
        };
        let each: Each = Box::new(move |tell| {
            let event = Event::about(tell, On::Focus(handle.clone()));
            Some(events::Job::new(event).into())
        });
        let watch = self.watch(&node, FollowGroup::Base, each);
        Reach::Watched {
            node,
            watch,
            review: Review::Unset,
        }
    }

    /// The focus of the commit `of`, held detached, is attached again at
    /// `node` when its program reports it, `identity`, focused; otherwise
    /// nothing changes.
    fn reattach(&mut self, of: FocusGeneration, identity: Option<&Identity>, node: IdRef<Node>) {
        if !self.core.focus.detached_is(of, identity) {
            return;
        }
        let generation = self.core.focus.next();
        let reach = self.reach(generation, node);
        self.core.focus.reattach(generation, reach);
    }

    /// Keeps a late result about the commit `of` in `slot`, or drops it.
    pub(in crate::machinery) fn keep_for(
        &mut self,
        of: FocusGeneration,
        slot: FocusSlot,
        ticket: Ticket,
    ) {
        if let Err(ticket) = self.core.focus.keep(of, slot, ticket) {
            drop(ticket);
            self.log(Decision::NotFocused(NotKept::Late(slot)));
        }
    }

    /// Writes the review position of the commit `of`, or drops it: a range
    /// for an older commit is logged, and a follow's `Unset` is not, as
    /// NVDA's `handleCaretMove` returns for an object no longer the
    /// navigator (`review.py` 165 to 176).
    fn review_to(&mut self, of: FocusGeneration, review: Review) {
        match self.core.focus.review_to(of, review) {
            Ok(()) | Err(Review::Unset) => {}
            Err(Review::Text { .. }) => self.log(Decision::NotFocused(NotKept::Review)),
        }
    }
}

impl crate::Core {
    /// The commit's transition: the focus's record, then the settings'
    /// hold, which judges the line before and after, then the judge of the
    /// focus speech not yet ended. The utterances it finds expired.
    fn commit(
        &mut self,
        generation: FocusGeneration,
        commit: Commit,
        reach: Reach,
    ) -> (Lent, Vec<UtteranceId>) {
        let before = self
            .focus
            .line()
            .map(|line| line.names().cloned().collect());
        let kept = self.focus.menu_item_under(&commit.focus);
        let lent = self.focus.commit(generation, commit, reach);
        let say_all = matches!(commands::say_all_reads(self), SayAllAtPress::Running(_));
        if let Some(line) = self.focus.line() {
            self.settings.committed(before, &line.focus().app, say_all);
        }
        (lent, self.expired(kept.as_ref()))
    }

    /// The focus utterances whose subject the line just committed no longer
    /// holds, NVDA's `_checkIfValid` (`eventHandler.py` 208 to 218): one is
    /// current while its control is the focus or one of its ancestors, or is
    /// the menu item `kept`. A control with no identity never is.
    // TODO(port): the foreground object's speech is kept too
    // (`isForegroundObject`), once Core has a foreground record
    // (`docs/roadmap/skeleton.md`, "The slice's foundation").
    fn expired(&self, kept: Option<&Identity>) -> Vec<UtteranceId> {
        let line = self.focus.line();
        self.utterances.expired(|subject| match subject {
            Announced::Control(id) => {
                line.is_some_and(|line| line.holds(id)) || kept.is_some_and(|kept| kept.is(id))
            }
            Announced::Unidentified => false,
        })
    }

    /// The focus's record.
    #[must_use]
    pub const fn focus(&self) -> &Focus {
        &self.focus
    }

    /// Commits a focus no reader read, for a test or a replay: a line of
    /// one entry in `window`, with no identity and nothing read, found as the
    /// node with its watch's ticket or not found. The last focus accepted is
    /// left as it was.
    ///
    /// # Panics
    ///
    /// Never: every property is answered.
    #[cfg(any(test, feature = "sim"))]
    #[expect(clippy::expect_used, reason = "every property is answered")]
    pub fn commit_focus_fixture(
        &mut self,
        reach: Option<(IdRef<Node>, Ticket)>,
        window: NodeWindow,
    ) {
        let nothing = ControlRead::PROPERTIES.iter().map(|id| PropertyRead {
            id: *id,
            value: Ok(None),
        });
        let read = ControlRead::parse(PropertyReads(nothing.collect()));
        let read = read.expect("every property answered");
        // Core holds no program's name, and no listener told this
        // window's: it names none.
        let app = AppName::NotRead;
        let unnamed = Unnamed {
            identity: None,
            window,
            read,
        };
        let commit = Commit {
            focus: LineEntry::new(unnamed, app),
            walked: Vec::new(),
            met: None,
            accepted: None,
        };
        let reach = match reach {
            Some((node, watch)) => Reach::Watched {
                node,
                watch,
                review: Review::Unset,
            },
            None => Reach::Unfound,
        };
        let generation = self.focus.next();
        // A fixture's commit drops no stale speech: no job's speech awaits it.
        let _expired = self.commit(generation, commit, reach);
    }
}

impl FocusNode {
    /// A question about the focus.
    #[must_use]
    pub fn plan(&self) -> FocusPlan {
        FocusPlan {
            focus: self.clone(),
            plan: Plan::new(),
        }
    }

    /// A caret key's question about the focus, whose watch waits as `wait`
    /// says. Core writes the watch's step, about the focus's node, at place 0.
    #[must_use]
    pub fn after_key(&self, wait: CaretWait) -> (FocusAfterKey, Handle<CaretWatch>) {
        let (question, watch) = AfterKey::new(wait);
        let question = FocusAfterKey {
            focus: self.clone(),
            question,
        };
        (question, watch)
    }

    /// Its node, for a test that watches it beside the focus's own watch.
    #[cfg(test)]
    pub(crate) const fn test_node(&self) -> &IdRef<Node> {
        &self.node
    }

    /// Its node without the number of its commit, for say-all to read
    /// whatever is focused since.
    #[must_use]
    pub fn keep(self) -> KeptNode {
        KeptNode { node: self.node }
    }

    /// A subject naming the focus's node, new for each step.
    fn subject(&self) -> Subject {
        Subject::from(&self.node)
    }
}

/// Implements the steps of a question about the focus.
macro_rules! about_focus {
    ($question:ident, $plan:ident) => {
        impl $question {
            /// Adds a step about the focus: `step` is given a subject naming
            /// its node, a new one for each step. Moving that subject into
            /// another question works against this, and no review allows it
            /// (`books/dev/src/reference/crates/verbatim-core-rewrite.md`,
            /// "The focus").
            pub fn about<S: Step>(&mut self, step: impl FnOnce(Subject) -> S) -> Handle<S> {
                let subject = self.focus.subject();
                self.$plan.add(step(subject))
            }

            /// Adds a step that names something else, such as an earlier
            /// step's answer.
            pub fn add<S: Step>(&mut self, step: S) -> Handle<S> {
                self.$plan.add(step)
            }

            /// How a later step names the step of `handle`.
            ///
            /// # Errors
            ///
            /// [`NoPlace`] when `handle` names no step of this plan, which a
            /// job passes up as a defect.
            pub fn place<S>(&self, handle: &Handle<S>) -> Result<StepPlace, NoPlace> {
                self.$plan.place(handle)
            }

            /// What the step of `handle` answers, as a later step's subject.
            ///
            /// # Errors
            ///
            /// As `place`.
            pub fn result<S>(&self, handle: &Handle<S>) -> Result<Subject, NoPlace> {
                self.$plan.result(handle)
            }

            /// A point of what the step of `handle` answers.
            ///
            /// # Errors
            ///
            /// As `place`.
            pub fn point<S>(&self, handle: &Handle<S>, of: PointOf) -> Result<Point, NoPlace> {
                self.$plan.point(handle, of)
            }

            /// The focus it is about.
            #[must_use]
            pub const fn focus(&self) -> &FocusNode {
                &self.focus
            }
        }
    };
}

about_focus!(FocusPlan, plan);
about_focus!(FocusAfterKey, question);

impl FocusPlan {
    /// The request, and what it is about.
    pub(in crate::machinery) fn prepare(self) -> (Thing, FocusGeneration, Prepared<Answers>) {
        let about = Thing::from(&self.focus.node);
        (about, self.focus.of, self.plan.prepare())
    }
}

impl KeptNode {
    /// A question about its node.
    #[must_use]
    pub fn plan(&self) -> KeptPlan {
        KeptPlan {
            node: self.node.clone(),
            plan: Plan::new(),
        }
    }
}

impl KeptPlan {
    /// Adds a step about the node: `step` is given a subject naming it, a
    /// new one for each step.
    pub fn about<S: Step>(&mut self, step: impl FnOnce(Subject) -> S) -> Handle<S> {
        let subject = Subject::from(&self.node);
        self.plan.add(step(subject))
    }

    /// Adds a step that names something else, such as an earlier step's
    /// answer.
    pub fn add<S: Step>(&mut self, step: S) -> Handle<S> {
        self.plan.add(step)
    }

    /// How a later step names the step of `handle`.
    ///
    /// # Errors
    ///
    /// [`NoPlace`] when `handle` names no step of this plan.
    pub fn place<S>(&self, handle: &Handle<S>) -> Result<StepPlace, NoPlace> {
        self.plan.place(handle)
    }

    /// A point of what the step of `handle` answers.
    ///
    /// # Errors
    ///
    /// As [`place`](Self::place).
    pub fn point<S>(&self, handle: &Handle<S>, of: PointOf) -> Result<Point, NoPlace> {
        self.plan.point(handle, of)
    }

    /// What it is about, and the plan, to ask with [`Cx::ask`]: a node whose
    /// reader has ended is answered "not there", unsent.
    #[must_use]
    pub fn asked(self) -> (Thing, Plan) {
        (Thing::from(&self.node), self.plan)
    }
}

impl FocusAfterKey {
    /// The request, its watch about the focus's node, and what it is about.
    pub(in crate::machinery) fn prepare(self) -> (Thing, Prepared<Answers>) {
        let about = Thing::from(&self.focus.node);
        let subject = self.focus.subject();
        (about, self.question.prepare(subject))
    }
}

impl FocusHandle {
    /// Its node, when its program reports it focused and its reader runs.
    #[must_use]
    pub fn node(&self) -> Option<FocusNode> {
        let node = self.node.clone()?;
        Some(FocusNode { node, of: self.of })
    }

    pub(crate) const fn at(&self) -> LineAt {
        LineAt {
            of: self.of,
            place: 0,
        }
    }
}

impl AncestorNode {
    pub(crate) const fn at(&self) -> LineAt {
        self.0
    }
}

/// The focus jobs: what a UI Automation focus becomes, and a detached
/// focus attached again at its program's new outpost.
#[derive(Debug)]
pub struct Job(Kind);

#[derive(Debug)]
enum Kind {
    Gain(Box<Event<Focused>>),
    Reattach(ProcessRun),
}

/// The object a focus that waits as one names: of its own API, as only a
/// focus dropped as it arrives names an element its reader keeps nothing
/// for ([`dropped_on_arrival`]).
#[derive(Debug)]
enum Focused {
    /// A UI Automation focus's element.
    Element(EventElement),
    /// An MSAA focus's object.
    Msaa(MsaaIds),
}

impl KeptElement for Focused {
    fn kept_element(&self) -> Option<&EventElement> {
        match self {
            Self::Element(element) => Some(element),
            Self::Msaa(_) => None,
        }
    }
}

impl Job {
    /// The focus job of `tell`, a focus that waits as one; `None` when it
    /// names no object of its own API, which no reader tells.
    pub(in crate::machinery) fn parse(tell: Tell) -> Option<Self> {
        let identity = tell.identity();
        let object = match &tell.object {
            Told::Element { token, .. } if tell.kind == EventKind::UiaFocus => {
                Focused::Element(EventElement::new(token.clone(), identity))
            }
            Told::Msaa(ids) if tell.kind == EventKind::MsaaFocus => Focused::Msaa(*ids),
            Told::Element { .. } | Told::Msaa(_) | Told::Followed { .. } | Told::Node(_) => {
                return None;
            }
        };
        Some(Self(Kind::Gain(Box::new(Event::about(tell, object)))))
    }

    /// Attaches a focus detached on `run` again, once `run`'s new outpost is
    /// up (`docs/design/protocol.md`, change 1).
    pub(in crate::machinery) const fn reattach(run: ProcessRun) -> Self {
        Self(Kind::Reattach(run))
    }
}

impl From<Job> for features::Job {
    fn from(job: Job) -> Self {
        Self::Focus(job)
    }
}

impl Entry for Job {
    fn name(&self) -> &'static str {
        match self.0 {
            Kind::Gain(_) => "focus",
            Kind::Reattach(_) => "reattach",
        }
    }

    fn run(self, cx: Cx) -> Running {
        match self.0 {
            Kind::Gain(event) => Box::pin(gain(cx, *event)),
            Kind::Reattach(run) => Box::pin(reattach(cx, run)),
        }
    }
}

/// A focus detached on `run` becomes live again, silently, when `run`'s new
/// outpost reports the same element focused: only its node is found again,
/// under a new commit's number, so that nothing held across a wait writes
/// into it. Nothing is spoken, announced or told to the profiles.
async fn reattach(mut cx: Cx, run: ProcessRun) -> Result<(), GaveUp> {
    let detached = cx.read_for(|core, run| core.focus.detached_on(*run), run);
    let Some((of, window)) = detached else {
        return Ok(());
    };
    let found = cx
        .ask_prepared(Thing::from(&window), focus_of::<()>())
        .await;
    let Ok(found) = found else {
        return Ok(());
    };
    cx.with(true, |shared| {
        shared.reattach(of, found.identity.as_ref(), found.node);
    });
    Ok(())
}

/// The focus job, in NVDA's order: a UI Automation focus's or an MSAA
/// focus's.
async fn gain(cx: Cx, event: Event<Focused>) -> Result<(), GaveUp> {
    match event.object() {
        Focused::Element(element) => gain_element(cx, &event, element).await,
        Focused::Msaa(ids) => gain_object(cx, &event, *ids).await,
    }
}

property_set! {
    /// What an MSAA focus's window is asked when no verdict on it stands.
    struct ProviderRead, ProviderReadFields { provider: props::UiaProvider }
}

property_set! {
    /// What the live walk for `shouldAllowIAccessibleFocusEvent` reads.
    struct StatesRead, StatesReadFields { states: props::States }
}

/// A UI Automation focus, judged native as it arrived
/// ([`dropped_on_arrival`]).
async fn gain_element(
    mut cx: Cx,
    event: &Event<Focused>,
    element: &EventElement,
) -> Result<(), GaveUp> {
    // Whether this job ran the committed focus's waiting watch items: once
    // at most, so a pumped item that moves the focus starts it again once.
    let mut pumped = false;
    loop {
        // Acceptance and the repeat test, judged together.
        // TODO(port): acceptance, NVDA's `shouldAcceptEvent`, `eventHandler.py` 481 to 599.
        // TODO(port): NVDA judges the repeat as the focus arrives, against
        // the last focus queued, `eventHandler.lastQueuedFocusObject`
        // (`UIAHandler/__init__.py` 902 to 917, `eventHandler.py` 177 to
        // 183), so a repeat never counts as a focus pending. Core holds no
        // last focus queued, only the last accepted, so the repeat is judged
        // here at the job's turn, and a waiting repeat ends a caret watch.
        // The queue judges only the keyboard focus and whether the focus is
        // native as the tell arrives (`dropped_on_arrival`).
        let held = cx.read(|core| core.focus.held());
        if drops(&held.accepted, event.checked()) {
            return Ok(());
        }
        // The read, its walk stopping at the line held or at an MSAA window.
        let heard = cx.read_event::<ControlRead>(element, held.known.clone(), MAX_DEPTH);
        let heard = heard.await?;
        // TODO(port): a failed walk commits the focus without its UI Automation
        // ancestors (docs/parity/focus-events.md, "A focus whose element is gone
        // before its read"); here it ends the job.
        let line = heard.line?;
        let mut walked: Vec<_> = line
            .ancestors
            .into_iter()
            .map(|found| (Unnamed::of(found), Kept::Unkept))
            .collect();
        let mut end = line.end;
        // The program's focus, with the walk on through MSAA when the
        // listener's ended at an MSAA window (ADR 0003, "A UI Automation
        // focus read"); a completion that fails leaves the listener's part,
        // which meets nothing.
        let mut found = None;
        if let WalkEnd::Msaa(window) = end {
            end = WalkEnd::Top;
            let left = MAX_DEPTH.saturating_sub(u32::try_from(walked.len()).unwrap_or(MAX_DEPTH));
            let asked = completion::<ControlRead>(window, held.known.clone(), left);
            match cx.ask_prepared(Thing::from(event), asked).await {
                Ok(completed) => {
                    if let Ok(line) = completed.line {
                        let ancestors = line.ancestors.into_iter();
                        walked.extend(ancestors.map(|found| {
                            let node = Kept::Node(found.node.clone());
                            (Unnamed::of(found), node)
                        }));
                        end = line.end;
                    }
                    let focus = completed.focus.map(|found| (found.identity, found.node));
                    found = Some(focus.map_err(NotRead::Step));
                }
                Err(why @ (Unanswered::NotResponding | Unanswered::Left)) => {
                    return Err(why.into());
                }
                // The walk's part is kept, which meets nothing past the window.
                Err(Unanswered::NotThere | Unanswered::ReaderEnded | Unanswered::Malformed) => {}
            }
        }
        let met = met(end, &held.places)?;
        // The narrow ordering rule (ADR 0003): a focus inside the committed
        // one comes after that focus's waiting changes, which another process
        // told.
        if !pumped
            && met == Some(0)
            && let Some((watch, walked_at)) = cx.read(pumped_watch)
        {
            pumped = true;
            cx.run_watch_pending(watch).await;
            // Read again by the same function, so the world-change check
            // takes it as read after the pump.
            if cx.read(pumped_watch).map(|(_, now)| now) != Some(walked_at) {
                continue;
            }
        }
        // The node: the program's focus, when it is the element read.
        // TODO(port): find the element by its path first (ADR 0001, "The outpost's
        // own element"); until then a focus has no node when its program reports
        // another element as focused, as Start's search results do.
        let found = if let Some(found) = found {
            found
        } else {
            let asked = cx.ask_prepared(Thing::from(event), focus_of::<()>());
            let found = asked.await;
            found.map(|found| (found.identity, found.node))
        };
        let node = match found {
            Ok((identity, node)) => match (&identity, &heard.element.identity) {
                (Some(focused), Some(read)) if focused.is(read) => NodeFound::Node(node),
                _ => NodeFound::Unfound,
            },
            Err(NotRead::Unanswered(why @ (Unanswered::NotResponding | Unanswered::Left))) => {
                return Err(why.into());
            }
            Err(NotRead::Unanswered(Unanswered::ReaderEnded)) => NodeFound::ReaderEnded,
            Err(NotRead::Unanswered(_) | NotRead::Step(_)) => NodeFound::Unfound,
        };
        // TODO(port): the application switch and its hooks (ADR 0003,
        // "Extensions"), and the foreground entry that empties the last focus
        // accepted (ADR 0003, "The ancestors Core already knows and leaving a
        // window").
        let commit = Commit {
            focus: Unnamed::of(heard.element),
            walked,
            met,
            accepted: Some(Accepted::Element(element.token().clone())),
        };
        commit_and_run(&mut cx, node, commit).await;
        return Ok(());
    }
}

/// An MSAA focus (`IAccessibleHandler/__init__.py` 692 to 787).
// TODO(port): the SDM and Java rules (707 to 734).
async fn gain_object(mut cx: Cx, event: &Event<Focused>, ids: MsaaIds) -> Result<(), GaveUp> {
    // A focus in a UI Automation window is not NVDA's (576 to 582): judged
    // at the job's first turn, and where nothing judges it, by a probe of
    // the window the job asks for. Its window is the event's, whose facts
    // the listener read into the tell, so the class and the verdict are of
    // one window, as NVDA uses the event's window for both.
    let api = api_at_first_turn(&cx, event, ids.window);
    if api == Some(Backend::Uia) {
        return Ok(());
    }
    if api.is_none() {
        // The probe is the window's own fact, read by its handle with
        // no MSAA object, as NVDA's `isUIAWindow` reads it
        // (`IAccessibleHandler/__init__.py` 577).
        let subject = Subject::Window {
            which: WindowOf::Handle(ids.window),
            backend: Backend::Msaa,
            visible: false,
        };
        let read = cx.ask(Thing::from(event), ReadStep::<ProviderRead>::of(subject));
        // The outpost answers the probe for every window, and fails
        // the read when the window has gone: an answer without it is
        // malformed, as is a failed probe read, which the reader never
        // sends, and ends the
        // job, as an exception raised in NVDA's
        // check ends its event's handling (576). A probe that timed out
        // answers "no provider", as NVDA's cancelled check does
        // (`docs/parity/backends.md`, "The UIA provider probe").
        let Ok(Some(&probe)) = read.await?.provider() else {
            return Err(Unanswered::Malformed.into());
        };
        // The reducer wrote it as the answer arrived, standing from its
        // start, as NVDA's verdict stands from before its check
        // (`UIAHandler/__init__.py` 1371 to 1378); the job judges by its own
        // probe, as NVDA's check answers its own.
        if probe.answer.backend() == Backend::Uia {
            return Ok(());
        }
    }
    let mut pumped = false;
    loop {
        let held = cx.read(|core| core.focus.held());
        let asked = of_msaa_event::<ControlRead>(ids, held.known.clone(), MAX_DEPTH);
        let reached = cx.ask_prepared(Thing::from(event), asked).await?;
        // The repeat test, on the object read after the redirect.
        if repeats(&held.accepted, reached.object.identity.as_ref()) {
            return Ok(());
        }
        // TODO(port): a failed walk commits the focus without its
        // ancestors, as the UI Automation focus's should.
        let line = reached.line?;
        // NVDA's `shouldAllowIAccessibleFocusEvent`
        // (`NVDAObjects/IAccessible/__init__.py` 874 to 892): the object or
        // an ancestor is focused, read live.
        let focused = |read: &ControlRead| {
            read.states()
                .or_empty()
                .is_some_and(|states| states.contains(State::Focused))
        };
        let mut allowed = focused(&reached.object.read)
            || line.ancestors.iter().any(|found| focused(&found.read));
        if !allowed && matches!(line.end, WalkEnd::Met(_)) {
            allowed = focused_above(&mut cx, &reached.object.node).await?;
        }
        if !allowed {
            return Ok(());
        }
        let met = met(line.end, &held.places)?;
        if !pumped
            && met == Some(0)
            && let Some((watch, walked_at)) = cx.read(pumped_watch)
        {
            pumped = true;
            cx.run_watch_pending(watch).await;
            if cx.read(pumped_watch).map(|(_, now)| now) != Some(walked_at) {
                continue;
            }
        }
        let walked = line.ancestors.into_iter().map(|found| {
            let node = Kept::Node(found.node.clone());
            (Unnamed::of(found), node)
        });
        let identity = reached.object.identity.clone();
        let node = reached.object.node.clone();
        let commit = Commit {
            focus: Unnamed::of(reached.object),
            walked: walked.collect(),
            met,
            accepted: Some(Accepted::Object(identity)),
        };
        commit_and_run(&mut cx, NodeFound::Node(node), commit).await;
        return Ok(());
    }
}

/// Whether an ancestor of `node` above those its walk read is focused: the
/// walk met the line held, whose states were read at their commit, so they
/// are read again, live, to the first focused one or the top.
async fn focused_above(cx: &mut Cx, node: &IdRef<Node>) -> Result<bool, GaveUp> {
    let walk = Ancestors::<StatesRead> {
        subject: Subject::from(node),
        until: Vec::new(),
        depth: MAX_DEPTH,
        include_subject: false,
        set: PhantomData,
    };
    let line = cx.ask(node, walk).await?;
    let mut ancestors = line.ancestors.iter();
    Ok(ancestors.any(|found| {
        found
            .read
            .states()
            .or_empty()
            .is_some_and(|states| states.contains(State::Focused))
    }))
}

/// The committed focus's watch, with the number of the commit it watches,
/// which the focus job reads before its pump and again after it.
fn pumped_watch(core: &Core) -> Option<(WatchPump, FocusGeneration)> {
    let watch = WatchPump(core.focus.watch()?);
    Some((watch, core.focus.held_generation()?))
}

/// The committed focus's watch, as the focus job's pump runs its items: the
/// one pause of a watch alone (ADR 0003, "The narrow ordering rule"), which
/// only this module makes.
#[derive(Clone, Copy, Debug)]
pub(in crate::machinery) struct WatchPump(Awaited);

impl WatchPump {
    /// The watch.
    pub(in crate::machinery) const fn of(self) -> Awaited {
        self.0
    }
}

/// The place in the held line of the entry a walk that ended at `end` met,
/// `None` when it met none.
fn met(end: WalkEnd, places: &[usize]) -> Result<Option<usize>, Unanswered> {
    match end {
        WalkEnd::Met(place) => {
            let place = usize::try_from(place).ok();
            let met = place.and_then(|place| places.get(place).copied());
            Ok(Some(met.ok_or(Unanswered::Malformed)?))
        }
        // A walk the listener ended at an MSAA window is completed before
        // it is judged; one ending below the top otherwise enters only the
        // ancestors read, and meets nothing.
        WalkEnd::Top
        | WalkEnd::ProcessBoundary
        | WalkEnd::Msaa(_)
        | WalkEnd::ParentFailed { .. }
        | WalkEnd::PlainFrom(_) => Ok(None),
    }
}

/// Commits the focus, stops all speech when the walk met nothing (NVDA's default
/// `event_foreground`, at a difference level of 1 or less) or else drops the
/// stale focus speech, no longer current (`eventHandler.py` 388 to 400), then runs
/// the `FocusEntered` list for each ancestor entered, outermost first, and
/// the `GainFocus` list. A failure, logged by its entry, ends only its list; a
/// focus executed inside them ends the rest.
async fn commit_and_run(cx: &mut Cx, found: NodeFound, commit: Commit<Unnamed>) {
    let cuts = commit.met.is_none();
    let (Lent { gained, entered }, expired) =
        cx.with(true, |shared| shared.commit_focus(found, commit));
    // Stopping all speech has already ended every utterance dropping
    // stale speech would name.
    if cuts {
        cx.with(true, Shared::stop_all_speech);
    } else if !expired.is_empty() {
        cx.with(true, |shared| shared.drop_stale_speech(expired));
    }
    let (focus, gained, behaviours) = gained;
    let entered = entered
        .into_iter()
        .map(|(ancestor, data, behaviours)| (On::Ancestor(ancestor), data.into(), behaviours));
    let gained = (On::Focus(focus), gained.into(), behaviours);
    for (on, what, behaviours) in entered.chain([gained]) {
        let number = cx.nesting.number();
        let behaviours = Judged::chosen(behaviours);
        match events::run(cx, &on, what, behaviours, Start::Top, number).await {
            Ok(()) | Err(Ended::GaveUp(_)) => {}
            Err(Ended::Refocused(_)) => return,
        }
    }
}

impl Cx {
    /// Writes `review` as the review position of the committed focus, if
    /// `focus` names the commit held; otherwise drops it, logging a range
    /// as written for a focus no longer committed.
    pub fn review_to(&mut self, focus: &FocusNode, review: Review) {
        let of = focus.of;
        self.with(true, |shared| shared.review_to(of, review));
    }

    /// Commits `node` as the focus now and runs its lists, nested in this
    /// job: NVDA's `executeEvent("gainFocus", obj)`, which has neither the
    /// acceptance nor the repeat test (`eventHandler.py` 312 to 359), nor the
    /// pump of the old focus's watch. The readers' last focus is left as it
    /// was.
    ///
    /// # Errors
    ///
    /// Once it has committed, always [`Ended::Refocused`], so that `?` ends
    /// every event that ran it and no entry runs on a focus replaced; before,
    /// a read that failed, with the focus unchanged.
    pub async fn focus_now(&mut self, node: IdRef<Node>) -> Result<Infallible, Ended> {
        self.descend()?;
        let executed = execute(self, node).await;
        self.leave();
        executed?;
        self.log(Decision::Refocused(self.running()));
        Err(Ended::Refocused(Refocused::new()))
    }
}

/// Reads `node` and its ancestors up to the line held, and commits it.
async fn execute(cx: &mut Cx, node: IdRef<Node>) -> Result<(), GaveUp> {
    let held = cx.read(|core| core.focus.held());
    let mut plan = Plan::new();
    let read = plan.add(ReadStep::<ControlRead>::of(Subject::from(&node)).with_node());
    let line = plan.add(Ancestors::<ControlRead> {
        subject: Subject::from(&node),
        until: held.known,
        depth: MAX_DEPTH,
        include_subject: false,
        set: PhantomData,
    });
    let mut got = cx.ask(&node, plan).await?;
    let found = got.get(read)?;
    // TODO(port): a failed walk commits the focus without its ancestors, as
    // the focus job's should.
    let line = got.get(line)?;
    let met = met(line.end, &held.places)?;
    let walked = line.ancestors.into_iter().map(|found| {
        let node = Kept::Node(found.node.clone());
        (Unnamed::of(found), node)
    });
    let walked = walked.collect();
    let commit = Commit {
        focus: Unnamed::of(found),
        walked,
        met,
        accepted: None,
    };
    commit_and_run(cx, NodeFound::Node(node), commit).await;
    Ok(())
}

// So a waiting focus job, and what a reaction is lent, hold no `Cx`.
const _: () = {
    const fn sent<T: Send>() {}
    sent::<Job>();
    sent::<FocusHandle>();
    sent::<FocusPlan>();
    sent::<FocusAfterKey>();
    sent::<KeptNode>();
    sent::<KeptPlan>();
    sent::<Review>();
};
