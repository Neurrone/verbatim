//! The focus's record: the committed focus's lifecycle and its generation, and
//! the named transitions that write them. It holds no job. It is the focus's
//! record module for kept facts: only it
//! makes a [`Seal`], so only it stamps, opens and judges an [`AsOf<Focus, T>`].
//! The focus job, its walk and its commit's other steps are the focus module's.

mod ancestry;
mod commits;
mod kept_facts;
mod named;
mod selection;

use std::collections::BTreeMap;
use std::iter;

use verbatim_model::{Role, UtteranceId, WindowHandle};
use verbatim_protocol::peer::{Identity, NodeRef, NodeWindow, PeerGeneration, ServedBy};

use super::WatchPump;
use super::instance::{Instance, Instances};
use crate::core::{Core, NotSend};
use crate::features::announcement::{Presented, Reported, Shape};
use crate::features::{FocusRead, FocusSlot};
use crate::machinery::as_of::{AsOf, FactOwner, Generation};
use crate::machinery::commands::AncestryNode;
use crate::machinery::dump::TopLevelApi;
use crate::machinery::failure::OrEmpty as _;
use crate::machinery::foreground::Foreground;
use crate::machinery::object::Undescribed;
use crate::machinery::settings::AppName;
use crate::machinery::speech::{Announced, Utterances};
use crate::machinery::text::HeldRange;
use crate::machinery::tickets::{Awaited, Ticket};
use crate::objects::behaviours::{Behaviours, Composed};

pub(super) use ancestry::AncestryEntry;
#[cfg(test)]
pub(crate) use ancestry::EntryFields;
use ancestry::HeldAncestry;
pub use ancestry::{ReportedAncestry, ReportedEntry, ReportedFocus};
use kept_facts::HandledNode;
pub use kept_facts::{
    AncestorNode, CaretFocus, FocusCommit, FocusHandle, FocusNode, Handled, Held, Located, Place,
    SoughtFocus,
};
pub(super) use kept_facts::{CaretNode, MOST_ANCESTORS, Next, Walk};
pub(super) use selection::LastSelection;
pub(crate) use selection::{Compared, Words};

/// What only this module makes: every stamp, opening and judgement of a
/// kept focus takes it.
#[derive(Debug)]
pub struct Seal(());

/// This module's seal.
const SEAL: Seal = Seal(());

impl FactOwner for Focus {
    type Seal = Seal;
    fn record(core: &Core) -> &Self {
        &core.focus
    }
}

/// The focus's record: the committed focus's lifecycle and its generation.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct Focus {
    now: Now,
    /// Bumped by every commit and reattach, never by a detach, which keeps
    /// its ancestry: the starting state is the first generation.
    #[serde(with = "crate::machinery::saved::held")]
    generation: Generation<Self>,
    /// The focuses queued or executed so far.
    instances: Instances,
    _not_send: NotSend,
}

/// The committed focus's lifecycle.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
enum Now {
    /// None is committed yet.
    Starting,
    /// One is committed.
    Live(Box<Live>),
    /// Its node's reader ended: what was known of it is kept, its references
    /// dropped.
    Detached(Box<Ancestry<()>>),
}

/// The committed focus.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
struct Live {
    /// The focus, then its ancestors, each with the node its program's
    /// outpost keeps for it; the focus's node is its reach's alone.
    ancestry: Ancestry<Kept>,
    reach: Reach,
    /// The late results begun for this focus, one place each.
    late: BTreeMap<FocusSlot, Ticket>,
}

/// The focus and its ancestors, nearest first, each ancestor with `N`. An
/// ancestry cannot lack its focus.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
struct Ancestry<N> {
    /// Which focus it is. A reattach keeps it, being no focus of its own.
    instance: Instance,
    focus: AncestryEntry,
    ancestors: Vec<(AncestryEntry, N)>,
    /// Whether its walk ended at [`MOST_ANCESTORS`], so that the desktop is
    /// above its outermost entry, whatever that one's window.
    limited: bool,
}

/// An ancestor's node, by which a later walk meets an MSAA ancestor, which
/// has no runtime id, by NVDA's equality (`api.py` 98 to 147).
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(super) enum Kept {
    /// The program's outpost keeps it as this node.
    Node(#[serde(with = "crate::machinery::saved::held")] NodeRef),
    /// It was read by the listener, which keeps nothing for Core.
    Unkept,
}

/// Whether the program's node of the focus was found.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(super) enum Reach {
    /// It was, and is watched; the review position in it is `review`, and
    /// the selection last read of its text `selection`.
    Watched {
        #[serde(with = "crate::machinery::saved::held")]
        node: NodeRef,
        watch: Ticket,
        review: Review,
        selection: LastSelection,
    },
    /// Its program reports another element focused.
    Unfound,
    /// Its program stopped answering before it was found, so the next key asks
    /// for it again; with the ticket of the search that is out, if one is, which
    /// goes with this focus, and beside which none is begun.
    Unanswered(Option<Ticket>),
}

/// The review position in the committed focus, which is the navigator
/// while the navigator follows the focus and no object navigation is built
/// (`api.py` 189 to 190 and 235 to 291): it belongs to one commit, which
/// starts it `Unset`, as NVDA's `setNavigatorObject(obj, isFocus=True)`
/// drops the review position at every focus (332 to 334). The range's
/// node is the reach's own.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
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

/// The committed focus, as the control plane's focus report shows it.
#[derive(Clone, Debug)]
pub enum Committed {
    /// None is committed yet.
    None,
    /// One is committed, by this commit's number.
    Live(u64, ReportedAncestry),
    /// Its reader ended, after this commit.
    Detached(u64, ReportedAncestry),
}

impl Default for Focus {
    fn default() -> Self {
        Self {
            now: Now::Starting,
            generation: Generation::first(&SEAL),
            instances: Instances::new(),
            _not_send: NotSend::default(),
        }
    }
}

impl Focus {
    /// The committed focus's node, while it is found and its reader runs.
    #[must_use]
    pub fn node(&self) -> Option<FocusNode> {
        let Now::Live(live) = &self.now else {
            return None;
        };
        let Reach::Watched { node, .. } = &live.reach else {
            return None;
        };
        let identity = live.ancestry.focus.identity.clone();
        let node = node.clone();
        Some(self.stamp(Located { identity, node }))
    }

    /// The committed focus's nearest window, also after its reader ended:
    /// read by the reducer's check in its own step.
    #[must_use]
    pub(in crate::machinery) fn window(&self) -> Option<&NodeWindow> {
        self.ancestry().map(|ancestry| &ancestry.focus().window)
    }

    /// The committed focus as an event's control.
    pub(in crate::machinery) fn handle(&self) -> Option<FocusHandle> {
        let focus = self.ancestry()?.focus();
        let node = match &self.now {
            Now::Starting => return None,
            Now::Live(live) => live.reach.handled(&focus.window),
            Now::Detached(_) => HandledNode::NoNode,
        };
        let identity = focus.identity.clone();
        Some(self.stamp(Handled { identity, node }))
    }

    /// The committed focus as a caret key reads it, `None` when it has no
    /// node to read or to look for.
    #[must_use]
    pub fn caret_focus(&self) -> Option<CaretFocus> {
        self.handle()?.caret_focus()
    }

    /// The subject of an announcement of `focus`, said now: always marked,
    /// since a handle names a control that was committed and announced, as
    /// NVDA keeps `wasGainFocusObj` set on an object announced while it was
    /// the focus (`eventHandler.py` 196 to 206, 234 to 235); `None`, so
    /// that the speech is dropped at the Say, when it is already stale by
    /// [`Focus::expired`]'s test, where NVDA's manager finds its command
    /// cancelled as it reaches it (`speech/manager.py` 501).
    // TODO(port): NVDA sets `wasGainFocusObj` only on an object that is the
    // focus as its speech is made, and never cancels one that never had it
    // (`eventHandler.py` 196 to 206, 211); every handle is taken as
    // announced here.
    pub(in crate::machinery) fn mark(&self, focus: &FocusHandle) -> Option<AsOf<Self, Announced>> {
        let identity = focus.open(&SEAL).identity.clone();
        let subject = identity.map_or(Announced::Unidentified, Announced::Control);
        let subject = focus.restamp(subject, &SEAL);
        // TODO(port): no menu item is kept at the Say, NVDA's
        // `isMenuItemOfCurrentFocus` (`eventHandler.py` 216, 244 to
        // 293).
        self.current(&subject, None).then_some(subject)
    }

    /// The subject of an announcement of the ancestry entry `at`, an ancestor
    /// the focus entered, said now: marked by its identity, `None` when its
    /// commit is no longer held or it is already stale.
    pub(in crate::machinery) fn mark_entry(
        &self,
        at: &AsOf<Self, Place>,
    ) -> Option<AsOf<Self, Announced>> {
        let identity = self.entry(at)?.identity.clone();
        let subject = identity.map_or(Announced::Unidentified, Announced::Control);
        let subject = at.restamp(subject, &SEAL);
        self.current(&subject, None).then_some(subject)
    }

    /// The focus utterances whose subject the ancestry just committed no longer
    /// holds, NVDA's `_checkIfValid` (`eventHandler.py` 208 to 218): one is
    /// current while its control is the focus or one of its ancestors, or is
    /// the menu item `kept`, or is the foreground object, NVDA's
    /// `isForegroundObject` (`eventHandler.py` 240 to 242), judged before
    /// the commit's foreground steps write it, as NVDA's removal runs before
    /// `setForegroundObject`.
    pub(in crate::machinery) fn expired(
        &self,
        utterances: &Utterances,
        kept: Option<&Identity>,
        foreground: &Foreground,
    ) -> Vec<UtteranceId> {
        utterances.expired(|subject| {
            self.current(subject, kept)
                || match subject.open(&SEAL) {
                    Announced::Control(id) => foreground.is(id),
                    Announced::Unidentified => false,
                }
        })
    }

    /// Whether a focus utterance's subject is current: its control is the
    /// focus or an ancestor, by NVDA's `==` (`eventHandler.py` 229 to 232
    /// and 237 to 238), or the menu item `kept`. A control with no identity
    /// is current only while nothing was committed since it was said.
    fn current(&self, subject: &AsOf<Self, Announced>, kept: Option<&Identity>) -> bool {
        match subject.open(&SEAL) {
            Announced::Control(id) => {
                self.ancestry().is_some_and(|ancestry| ancestry.holds(id))
                    || kept.is_some_and(|kept| kept.is(id))
            }
            Announced::Unidentified => self.generation.still(subject, &SEAL),
        }
    }

    /// The focus held, when the commit of `new` keeps its speech though it
    /// leaves the ancestry: an MSAA menu item, a check or radio one too, with `new` among its ancestors
    /// and an MSAA popup menu, as NVDA's `isMenuItemOfCurrentFocus`
    /// (`eventHandler.py` 244 to 293) keeps a submenu's item announced before
    /// its menu's focus.
    pub(super) fn menu_item_under(&self, new: &AncestryEntry) -> Option<Identity> {
        let ancestry = self.ancestry()?;
        let focus = ancestry.focus();
        let item = focus.identity.as_ref()?;
        let menu = new.identity.as_ref()?;
        let is_item = matches!(
            focus.read.role().or_empty(),
            Some(Role::MenuItem | Role::CheckMenuItem | Role::RadioMenuItem)
        ) && item.event_ids().is_some();
        let is_menu = new.read.role().or_empty() == Some(&Role::Menu) && menu.event_ids().is_some();
        let mut ancestors = ancestry.entries().skip(1);
        let under = ancestors.any(|entry| entry.identity.as_ref().is_some_and(|it| it.is(menu)));
        (is_item && is_menu && under).then(|| item.clone())
    }

    /// What the committed focus's watch's items wait in the queue as, while
    /// it is watched.
    fn watch(&self) -> Option<Awaited> {
        match &self.now {
            Now::Live(live) => match &live.reach {
                Reach::Watched { watch, .. } => Some(watch.of()),
                Reach::Unfound | Reach::Unanswered(_) => None,
            },
            Now::Starting | Now::Detached(_) => None,
        }
    }

    /// The committed focus's watch, as the focus job's pump runs its items,
    /// kept to judge by `still` once the pump is done.
    pub(in crate::machinery) fn watch_mark(&self) -> Option<AsOf<Self, WatchPump>> {
        Some(self.stamp(WatchPump(self.watch()?)))
    }

    /// The ancestry entry `at` names, while its commit is held: a place kept
    /// from one commit's ancestry is read by `still` alone, as NVDA reads its
    /// held object's properties where Verbatim reads what one commit's ancestry
    /// kept, by place.
    fn entry(&self, at: &AsOf<Self, Place>) -> Option<&AncestryEntry> {
        let place = self.place(at)?;
        self.ancestry()?.entries().nth(place)
    }

    /// The same, to change.
    fn entry_mut(&mut self, at: &AsOf<Self, Place>) -> Option<&mut AncestryEntry> {
        let place = self.place(at)?;
        match &mut self.now {
            Now::Starting => None,
            Now::Live(live) => live.ancestry.entries_mut().nth(place),
            Now::Detached(ancestry) => ancestry.entries_mut().nth(place),
        }
    }

    /// The place `at` names in the ancestry held, while it is still that
    /// ancestry.
    pub(in crate::machinery) fn place(&self, at: &AsOf<Self, Place>) -> Option<usize> {
        let still = self.generation.still(at, &SEAL);
        still.then_some(at.open(&SEAL).0)
    }

    /// The identity of the ancestry entry `at` names, while its commit is held.
    pub(in crate::machinery) fn identity_at(&self, at: &AsOf<Self, Place>) -> Option<&Identity> {
        self.entry(at)?.identity.as_ref()
    }

    /// The control that was `at` in its commit's ancestry, with `identity`, in
    /// the ancestry held now: at the same place while its commit is held, else
    /// the nearest entry of its identity; `None` when neither tells it.
    pub(in crate::machinery) fn find(
        &self,
        at: &AsOf<Self, Place>,
        identity: Option<&Identity>,
    ) -> Option<AncestryNode> {
        let place = self.place(at).or_else(|| {
            let identity = identity?;
            let is = |entry: &AncestryEntry| {
                let held = entry.identity.as_ref();
                held.is_some_and(|held| held.is(identity))
            };
            self.ancestry()?.entries().position(is)
        })?;
        Some(match place {
            0 => AncestryNode::Focus(self.handle()?),
            ancestor => AncestryNode::Ancestor(self.stamp(Place(ancestor))),
        })
    }

    /// The node of the ancestor `at` names, while its commit is held and its
    /// program's outpost keeps one.
    pub(in crate::machinery) fn ancestor_node(&self, at: &AsOf<Self, Place>) -> Option<NodeRef> {
        let ancestor = self.place(at)?.checked_sub(1)?;
        let Now::Live(live) = &self.now else {
            return None;
        };
        match live.ancestry.ancestors.get(ancestor)? {
            (_, Kept::Node(node)) => Some(node.clone()),
            (_, Kept::Unkept) => None,
        }
    }

    /// The node kept of the ancestry entry `at`, the focus or an ancestor.
    fn node_at(&self, at: &AsOf<Self, Place>) -> Option<NodeRef> {
        if self.place(at)? > 0 {
            return self.ancestor_node(at);
        }
        let Now::Live(live) = &self.now else {
            return None;
        };
        match &live.reach {
            Reach::Watched { node, .. } => Some(node.clone()),
            Reach::Unfound | Reach::Unanswered(_) => None,
        }
    }

    /// The ancestry entry `at` as a dialog with no description of its own,
    /// while its commit is held; `None` for any other.
    pub(in crate::machinery) fn undescribed_at(
        &self,
        at: &AsOf<Self, Place>,
    ) -> Option<Undescribed> {
        self.undescribed_as(at, &self.entry(at)?.read)
    }

    /// As [`Self::undescribed_at`], when the entry reads as `read`.
    pub(in crate::machinery) fn undescribed_as(
        &self,
        at: &AsOf<Self, Place>,
        read: &FocusRead,
    ) -> Option<Undescribed> {
        let entry = self.entry(at)?;
        Undescribed::of(
            (read, entry.composed.behaviours()),
            self.node_at(at),
            (&entry.window, entry.identity.as_ref()),
        )
    }

    /// The automation id of the entry a walk given the ancestry `held` met at
    /// `met`, `None` once another ancestry is held: the commit of that walk is
    /// then refused.
    pub(super) fn automation_id_met(
        &self,
        held: &AsOf<Self, Held>,
        met: Option<usize>,
    ) -> Option<String> {
        let entry = self.entry_met(held, met)?;
        entry.read.automation_id().or_empty().cloned()
    }

    /// The nearest window of the entry a walk given the ancestry `held` met
    /// at `met`, as [`Self::automation_id_met`].
    pub(super) fn window_met(
        &self,
        held: &AsOf<Self, Held>,
        met: Option<usize>,
    ) -> Option<WindowHandle> {
        Some(self.entry_met(held, met)?.window.handle)
    }

    /// The nearest window of the focus's nearest ancestor.
    pub(super) fn window_above(&self) -> Option<WindowHandle> {
        Some(self.ancestry()?.entries().nth(1)?.window.handle)
    }

    /// The entry a walk given the ancestry `held` met at `met`, `None` once
    /// another ancestry is held.
    fn entry_met(&self, held: &AsOf<Self, Held>, met: Option<usize>) -> Option<&AncestryEntry> {
        if !self.generation.still(held, &SEAL) {
            return None;
        }
        self.ancestry()?.entries().nth(met?)
    }

    /// What the presentability rules read of the ancestry entry `at`, while
    /// its commit is held.
    pub(crate) fn shape_at(&self, at: &AsOf<Self, Place>) -> Option<Shape> {
        self.entry(at).map(AncestryEntry::shape)
    }

    /// The process serving the ancestry entry `at`'s window, while its commit
    /// is held.
    pub(crate) fn served_at(&self, at: &AsOf<Self, Place>) -> Option<ServedBy> {
        self.entry(at).map(|entry| entry.window.process)
    }

    /// What the ancestry entry `at` names is presented as, from what was last
    /// read of it.
    pub(crate) fn presented_at(&self, at: &AsOf<Self, Place>) -> Option<Presented> {
        self.entry(at).map(AncestryEntry::presented)
    }

    /// As [`Self::presented_at`], when the entry reads as `read`.
    pub(in crate::machinery) fn presented_as(
        &self,
        at: &AsOf<Self, Place>,
        read: &FocusRead,
    ) -> Option<Presented> {
        self.entry(at).map(|entry| entry.presented_as(read))
    }

    /// The behaviours of the ancestry entry `at` names, kept since its commit.
    pub(crate) fn behaviours_at(&self, at: &AsOf<Self, Place>) -> Option<Behaviours> {
        self.entry(at).map(|entry| entry.composed.behaviours())
    }

    /// Each control of the ancestry, the focus then its ancestors, nearest
    /// first, with its behaviours and their facts, also after the focus's
    /// reader ended: what commands are found among as a key is pressed.
    pub(crate) fn ancestry_behaviours(&self) -> Vec<(AncestryNode, &Composed)> {
        let (Some(focus), Some(ancestry)) = (self.handle(), self.ancestry()) else {
            return Vec::new();
        };
        let ancestors = (1..).zip(ancestry.entries().skip(1)).map(|(place, entry)| {
            let ancestor = self.stamp(Place(place));
            (AncestryNode::Ancestor(ancestor), &entry.composed)
        });
        let focus = (AncestryNode::Focus(focus), &ancestry.focus().composed);
        iter::once(focus).chain(ancestors).collect()
    }

    /// The committed focus's behaviours with their facts, also after its
    /// reader ended.
    #[must_use]
    pub fn composed(&self) -> Option<&Composed> {
        self.ancestry().map(|ancestry| &ancestry.focus().composed)
    }

    /// Writes what the ancestry entry `at` names reads as now: `now` of what it
    /// last read as and its window. `None` once its commit is no longer held.
    /// This is the one write of it after the commit. A property whose read
    /// failed keeps what it was last read as; the answer has the failure, which
    /// the change is said by.
    pub(in crate::machinery) fn read_again(
        &mut self,
        at: &AsOf<Self, Place>,
        now: impl FnOnce(&FocusRead, &NodeWindow) -> FocusRead,
    ) -> Option<FocusRead> {
        let entry = self.entry_mut(at)?;
        let now = now(&entry.read, &entry.window);
        entry.read = now.or_held(&entry.read);
        Some(now)
    }

    /// What was last said of the ancestry entry `at` names.
    pub(crate) fn reported(&self, at: &AsOf<Self, Place>) -> Option<Reported> {
        self.entry(at).map(|entry| entry.reported.clone())
    }

    /// The same, for the announcement to write as it speaks.
    pub(crate) fn reported_mut(&mut self, at: &AsOf<Self, Place>) -> Option<&mut Reported> {
        self.entry_mut(at).map(|entry| &mut entry.reported)
    }

    /// What was read of the committed focus, then of each ancestor, nearest
    /// first, also after its reader ended.
    #[cfg(any(test, feature = "sim"))]
    #[must_use]
    pub fn reads(&self) -> Vec<&FocusRead> {
        let ancestry = self.ancestry().into_iter();
        ancestry
            .flat_map(HeldAncestry::entries)
            .map(|entry| &entry.read)
            .collect()
    }

    /// Each ancestry entry's every field, focus first, as the tests compare the
    /// record whole: its identity, window, program, read, what its place
    /// read, behaviours and what was said of it, the last four as their
    /// `Debug` text.
    #[cfg(test)]
    pub(crate) fn ancestry_fields(&self) -> Vec<EntryFields> {
        let ancestry = self.ancestry().into_iter();
        let entries = ancestry.flat_map(HeldAncestry::entries);
        entries
            .map(|entry| EntryFields {
                identity: entry.identity.as_ref().map(|it| format!("{it:?}")),
                window: entry.window.handle.get(),
                app: format!("{:?}", entry.app),
                read: format!("{:?}", entry.read),
                placed: format!("{:?}", entry.placed),
                composed: format!("{:?}", entry.composed),
                reported: format!("{:?}", entry.reported),
            })
            .collect()
    }

    /// The reference each ancestor of a live ancestry holds, nearest first, by
    /// its id: `None` for one the listener read.
    #[cfg(test)]
    pub(crate) fn kept_ids(&self) -> Vec<Option<verbatim_protocol::peer::Id>> {
        let Now::Live(live) = &self.now else {
            return Vec::new();
        };
        let kept = live.ancestry.ancestors.iter().map(|(_, kept)| match kept {
            Kept::Node(node) => Some(node.id()),
            Kept::Unkept => None,
        });
        kept.collect()
    }

    /// The generation of the commit held, live or detached, for a dump.
    #[cfg(any(test, feature = "sim"))]
    #[must_use]
    pub const fn generation(&self) -> Option<&Generation<Self>> {
        match self.now {
            Now::Starting => None,
            Now::Live(_) | Now::Detached(_) => Some(&self.generation),
        }
    }

    /// The committed focus as an event's control, for a replay's test to
    /// speak about it as its announcement does.
    #[cfg(any(test, feature = "sim"))]
    #[must_use]
    pub fn focus_handle(&self) -> Option<FocusHandle> {
        self.handle()
    }

    /// Whether a focus has been committed since Core started, a fact of
    /// its readiness.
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
        Some(node.open(&SEAL).node.object().of())
    }

    /// Whether the live ancestry holds a reference of the reader `run`: its
    /// focus's node, or an ancestor's.
    fn holds_of(&self, run: PeerGeneration) -> bool {
        let Now::Live(live) = &self.now else {
            return false;
        };
        let of = |node: &NodeRef| node.object().of() == run;
        let focus = match &live.reach {
            Reach::Watched { node, .. } => of(node),
            Reach::Unfound | Reach::Unanswered(_) => false,
        };
        let mut ancestors = live.ancestry.ancestors.iter();
        focus
            || ancestors.any(|(_, kept)| match kept {
                Kept::Node(node) => of(node),
                Kept::Unkept => false,
            })
    }

    /// The committed focus's window, whether its reader lives or ended;
    /// `None` before the first commit.
    pub(in crate::machinery) fn committed_window(&self) -> Option<NodeWindow> {
        self.ancestry()
            .map(|ancestry| ancestry.focus().window.clone())
    }

    /// The API a dump walks the committed focus's top-level window through:
    /// that of the outermost ancestor in the top-level window, else the
    /// focus's, or its nearest ancestor's when the focus is a plain window.
    /// Only entries a walk reads count, each by the API Core read it
    /// through. `None` with no focus, or an ancestry of plain windows alone.
    pub(in crate::machinery) fn top_level_api(&self) -> Option<TopLevelApi> {
        let ancestry = self.ancestry()?;
        let top = ancestry.focus().window.top_level;
        let walked =
            |entry: &AncestryEntry| Some((TopLevelApi::of(entry.api)?, entry.window.handle));
        let mut entries = ancestry.entries().filter_map(walked);
        let first = entries.next();
        let outermost = entries.filter(|(_, handle)| *handle == top).last();
        outermost.or(first).map(|(api, _)| api)
    }

    /// The committed focus, as the control plane's focus report shows it,
    /// by the number of its commit: read only by the reducer's report, in
    /// its own step (the sealing check), so that no job keeps the number.
    pub(in crate::machinery) fn control_report(&self) -> Committed {
        let reported = |held: HeldAncestry<'_>| ReportedAncestry {
            focus: ReportedFocus::of(held.focus()),
            // The focus is the ancestry's first entry.
            ancestors: held.entries().skip(1).map(ReportedEntry::of).collect(),
        };
        // The record's start is the first generation and each commit and
        // reattach the next, so the first commit reports 1, as the control
        // protocol's number has always counted.
        let number = self.generation.number(&SEAL).get() - 1;
        match &self.now {
            Now::Starting => Committed::None,
            Now::Live(live) => {
                Committed::Live(number, reported(HeldAncestry::Live(&live.ancestry)))
            }
            Now::Detached(ancestry) => {
                Committed::Detached(number, reported(HeldAncestry::Detached(ancestry)))
            }
        }
    }

    /// The program names of the ancestry held, the focus's first, then each
    /// ancestor's, nearest first: the stack's application layers.
    pub(crate) fn app_names(&self) -> impl Iterator<Item = &AppName> {
        self.ancestry().into_iter().flat_map(HeldAncestry::names)
    }

    /// The ancestry held, live or detached.
    const fn ancestry(&self) -> Option<HeldAncestry<'_>> {
        match &self.now {
            Now::Starting => None,
            Now::Live(live) => Some(HeldAncestry::Live(&live.ancestry)),
            Now::Detached(ancestry) => Some(HeldAncestry::Detached(ancestry)),
        }
    }

    /// `value`, as of the commit held.
    const fn stamp<T>(&self, value: T) -> AsOf<Self, T> {
        self.generation.stamp(value, &SEAL)
    }

    /// The committed focus's node with its review position, read together
    /// from one commit, while the node is found and its reader runs.
    #[cfg(any(test, feature = "sim"))]
    #[must_use]
    pub fn review(&self) -> Option<(FocusNode, Review)> {
        let Now::Live(live) = &self.now else {
            return None;
        };
        let node = self.node()?;
        match &live.reach {
            Reach::Watched { review, .. } => Some((node, review.clone())),
            Reach::Unfound | Reach::Unanswered(_) => None,
        }
    }

    /// Writes `review` as the review position of the committed focus, if
    /// `of` is still its node; otherwise gives it back. NVDA compares the
    /// navigator with `==` (`review.py` 175), which `still` matches here,
    /// since every commit starts the position unset and a range is anchored
    /// in one commit's node.
    pub(in crate::machinery) fn review_to(
        &mut self,
        of: &FocusNode,
        review: Review,
    ) -> Result<(), Review> {
        let still = self.generation.still(of, &SEAL);
        match &mut self.now {
            Now::Live(live) if still => match &mut live.reach {
                Reach::Watched { review: held, .. } => {
                    *held = review;
                    Ok(())
                }
                Reach::Unfound | Reach::Unanswered(_) => Err(review),
            },
            Now::Live(_) | Now::Starting | Now::Detached(_) => Err(review),
        }
    }
}

impl Reach {
    /// What a handle to the focus carries of it, the focus being in `window`.
    fn handled(&self, window: &NodeWindow) -> HandledNode {
        match self {
            Self::Watched { node, .. } => HandledNode::Node(node.clone()),
            Self::Unfound => HandledNode::NoNode,
            Self::Unanswered(_) => HandledNode::Sought(Box::new(window.clone())),
        }
    }
}

impl<N> Ancestry<N> {
    /// Its entries, the focus first, to change.
    fn entries_mut(&mut self) -> impl Iterator<Item = &mut AncestryEntry> {
        let ancestors = self.ancestors.iter_mut().map(|(entry, _)| entry);
        iter::once(&mut self.focus).chain(ancestors)
    }
}

#[cfg(test)]
mod tests {
    use verbatim_protocol::peer::{NodeApi, fixtures};

    use super::{Focus, Reach};
    use crate::machinery::focus::fixture_commit;

    /// A walk's ancestry is the commit's it was held from: a commit made since
    /// refuses it, so the job walks again.
    #[test]
    fn a_commit_refuses_an_ancestry_held_before_the_last_commit() {
        let one = |focus: &mut Focus| {
            fixture_commit(
                (focus, crate::tests::OWN),
                (NodeApi::Uia, fixtures::window(1)),
                Vec::new(),
            )
        };
        let mut focus = Focus::default();
        let stale = one(&mut focus);
        let first = one(&mut focus);
        let next = focus.next(&first).expect("its ancestry is the one held");
        let _lent = focus.commit(next, first, Reach::Unfound);
        assert!(focus.next(&stale).is_none());
        let fresh = one(&mut focus);
        assert!(focus.next(&fresh).is_some());
    }
}
