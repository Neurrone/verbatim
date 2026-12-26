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

use std::iter;

use verbatim_model::{Role, UtteranceId, WindowHandle};
use verbatim_protocol::peer::{Identity, NodeWindow, PeerGeneration};

use super::WatchPump;
use super::finding::CaretFocus;
use super::instance::{Instance, Instances};
use crate::core::{Core, NotSend};
use crate::features::FocusRead;
#[cfg(any(test, feature = "sim"))]
use crate::features::FocusSlot;
use crate::features::announcement::Reported;
use crate::machinery::as_of::{AsOf, FactOwner, Generation};
use crate::machinery::commands::AncestryNode;
use crate::machinery::control::{ControlRef, Reached};
use crate::machinery::dump::TopLevelApi;
use crate::machinery::failure::OrEmpty as _;
use crate::machinery::foreground::Foreground;
use crate::machinery::object::Control;
use crate::machinery::settings::AppName;
use crate::machinery::speech::{Announced, Utterances};
use crate::machinery::text::HeldRange;
use crate::objects::behaviours::Composed;

use ancestry::Ancestry;
pub(crate) use ancestry::AncestryEntry;
#[cfg(test)]
pub(crate) use ancestry::EntryFields;
pub(super) use ancestry::{Kept, Reach, Watched};
pub use ancestry::{ReportedAncestry, ReportedEntry, ReportedFocus};
pub use kept_facts::{AncestorNode, FocusCommit, FocusHandle, FocusNode, Held, Place, SoughtFocus};
pub(super) use kept_facts::{MOST_ANCESTORS, Next, Walk};
pub(crate) use selection::LastSelection;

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
    /// The committed focus, `None` before the first commit.
    now: Option<Box<Ancestry>>,
    /// Bumped by every commit and reattach, never by a detach, which keeps
    /// its ancestry: the starting state is the first generation.
    #[serde(with = "crate::machinery::saved::held")]
    generation: Generation<Self>,
    /// The focuses queued or executed so far.
    instances: Instances,
    _not_send: NotSend,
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
            now: None,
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
        self.handle()?.node()
    }

    /// The committed focus as it was read, also after its reader ended.
    pub(crate) fn focused(&self) -> Option<&Control> {
        self.now.as_ref().map(|ancestry| &ancestry.focus.control)
    }

    /// The committed focus as an event's control.
    pub(in crate::machinery) fn handle(&self) -> Option<FocusHandle> {
        Some(self.stamp(self.node_at(&self.stamp(Place(0)))?))
    }

    /// The committed focus as a caret key reads it, `None` when it has no
    /// node to read or to look for.
    #[must_use]
    pub fn caret_focus(&self) -> Option<CaretFocus> {
        CaretFocus::of(self.handle()?)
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
        let identity = focus.control().identity().cloned();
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
        let identity = self.entry(at)?.control.identity.clone();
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
                let mut held = (self.entries()).filter_map(|entry| entry.control.identity.as_ref());
                held.any(|held| held.is(id)) || kept.is_some_and(|kept| kept.is(id))
            }
            Announced::Unidentified => self.generation.still(subject, &SEAL),
        }
    }

    /// The focus held, when the commit of `new` keeps its speech though it
    /// leaves the ancestry: an MSAA menu item, a check or radio one too, with `new` among its ancestors
    /// and an MSAA popup menu, as NVDA's `isMenuItemOfCurrentFocus`
    /// (`eventHandler.py` 244 to 293) keeps a submenu's item announced before
    /// its menu's focus.
    pub(super) fn menu_item_under(&self, new: &Control) -> Option<Identity> {
        let focus = self.focused()?;
        let item = focus.identity.as_ref()?;
        let menu = new.identity.as_ref()?;
        let is_item = matches!(
            focus.read.role().or_empty(),
            Some(Role::MenuItem | Role::CheckMenuItem | Role::RadioMenuItem)
        ) && item.event_ids().is_some();
        let is_menu = new.read.role().or_empty() == Some(&Role::Menu) && menu.event_ids().is_some();
        let mut ancestors = self.entries().skip(1);
        let under = ancestors.any(|entry| {
            entry
                .control
                .identity
                .as_ref()
                .is_some_and(|it| it.is(menu))
        });
        (is_item && is_menu && under).then(|| item.clone())
    }

    /// The committed focus's watch, as the focus job's pump runs its items,
    /// kept to judge by `still` once the pump is done.
    pub(in crate::machinery) fn watch_mark(&self) -> Option<AsOf<Self, WatchPump>> {
        match self.now.as_ref()?.reach()? {
            Reach::Watched(watched) => Some(self.stamp(WatchPump(watched.watch.of()))),
            Reach::Unfound | Reach::Unanswered(_) => None,
        }
    }

    /// The ancestry that `stamp` was stamped with, while its commit is held: the
    /// one way back from a kept value to what the record holds. A value of one
    /// commit says nothing of another's ancestry, where NVDA holds the object
    /// and asks it.
    fn of<T>(&self, stamp: &AsOf<Self, T>) -> Option<&Ancestry> {
        let still = self.generation.still(stamp, &SEAL);
        self.now.as_deref().filter(|_| still)
    }

    /// The same, to change.
    fn of_mut<T>(&mut self, stamp: &AsOf<Self, T>) -> Option<&mut Ancestry> {
        let still = self.generation.still(stamp, &SEAL);
        self.now.as_deref_mut().filter(|_| still)
    }

    /// The ancestry entry `at` names, while its commit is held.
    pub(crate) fn entry(&self, at: &AsOf<Self, Place>) -> Option<&AncestryEntry> {
        self.of(at)?.entries().nth(at.open(&SEAL).0)
    }

    /// The same, to change: only this folder's writes do.
    fn entry_mut(&mut self, at: &AsOf<Self, Place>) -> Option<&mut AncestryEntry> {
        self.of_mut(at)?.entries_mut().nth(at.open(&SEAL).0)
    }

    /// The node of the focus `of`, with what is kept of it, while it is held
    /// and watched.
    pub(in crate::machinery::focus) fn watched<T>(
        &mut self,
        of: &AsOf<Self, T>,
    ) -> Option<&mut Watched> {
        match &mut self.of_mut(of)?.nodes.as_mut()?.reach {
            Reach::Watched(watched) => Some(watched),
            Reach::Unfound | Reach::Unanswered(_) => None,
        }
    }

    /// The place `at` names in the ancestry held, while it is still that
    /// ancestry.
    pub(in crate::machinery) fn place(&self, at: &AsOf<Self, Place>) -> Option<usize> {
        self.of(at).map(|_| at.open(&SEAL).0)
    }

    /// The entries of the ancestry held, the focus first, then each ancestor,
    /// nearest first, also after its reader ended.
    fn entries(&self) -> impl Iterator<Item = &AncestryEntry> {
        self.now.iter().flat_map(|ancestry| ancestry.entries())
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
                let held = entry.control.identity.as_ref();
                held.is_some_and(|held| held.is(identity))
            };
            self.entries().position(is)
        })?;
        Some(match place {
            0 => AncestryNode::Focus(self.handle()?),
            ancestor => AncestryNode::Ancestor(self.stamp(Place(ancestor))),
        })
    }

    /// The control at the ancestry entry `at`, the focus or an ancestor, while its
    /// commit is held, with the node its program's outpost keeps of it.
    pub(in crate::machinery) fn node_at(
        &self,
        at: &AsOf<Self, Place>,
    ) -> Option<ControlRef<Reached>> {
        let (ancestry, place) = (self.of(at)?, at.open(&SEAL).0);
        let node = match (place, ancestry.reach()) {
            (0, Some(reach)) => reach.found(),
            _ => ancestry.node(place).cloned().into(),
        };
        Some(self.entry(at)?.control.held(node))
    }

    /// The nearest window of the focus's nearest ancestor.
    pub(super) fn window_above(&self) -> Option<WindowHandle> {
        Some(self.entries().nth(1)?.control.window.handle)
    }

    /// The entry a walk given the ancestry `held` met at `met`, `None` once
    /// another ancestry is held: the commit of that walk is then refused.
    pub(super) fn entry_met(
        &self,
        held: &AsOf<Self, Held>,
        met: Option<usize>,
    ) -> Option<&AncestryEntry> {
        self.of(held)?.entries().nth(met?)
    }

    /// Each control of the ancestry, the focus then its ancestors, nearest
    /// first, with its behaviours and their facts, also after the focus's
    /// reader ended: what commands are found among as a key is pressed.
    pub(crate) fn ancestry_behaviours(&self) -> Vec<(AncestryNode, &Composed)> {
        let Some(focus) = self.handle() else {
            return Vec::new();
        };
        let above = (1..).map(|place| AncestryNode::Ancestor(self.stamp(Place(place))));
        let nodes = iter::once(AncestryNode::Focus(focus)).chain(above);
        let composed = self.entries().map(|entry| &entry.control.composed);
        nodes.zip(composed).collect()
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
        let control = &mut self.entry_mut(at)?.control;
        let now = now(&control.read, &control.window);
        control.read = now.or_held(&control.read);
        Some(now)
    }

    /// What was last said of the ancestry entry `at` names, for the announcement
    /// to write as it speaks.
    pub(crate) fn reported_mut(&mut self, at: &AsOf<Self, Place>) -> Option<&mut Reported> {
        self.entry_mut(at).map(|entry| &mut entry.reported)
    }

    /// What was read of the committed focus, then of each ancestor, nearest
    /// first, also after its reader ended.
    #[cfg(any(test, feature = "sim"))]
    #[must_use]
    pub fn reads(&self) -> Vec<&FocusRead> {
        self.entries().map(|entry| &entry.control.read).collect()
    }

    /// Each ancestry entry's every field, focus first, as the tests compare the
    /// record whole: its identity, window, program, read, what its place
    /// read, behaviours and what was said of it, the last four as their
    /// `Debug` text.
    #[cfg(test)]
    pub(crate) fn ancestry_fields(&self) -> Vec<EntryFields> {
        self.entries()
            .map(|entry| EntryFields {
                identity: entry.control.identity.as_ref().map(|it| format!("{it:?}")),
                window: entry.control.window.handle.get(),
                app: format!("{:?}", entry.control.app()),
                read: format!("{:?}", entry.control.read),
                placed: format!("{:?}", entry.control.placed),
                composed: format!("{:?}", entry.control.composed),
                reported: format!("{:?}", entry.reported),
            })
            .collect()
    }

    /// The reference each ancestor of a live ancestry holds, nearest first, by
    /// its id: `None` for one the listener read.
    #[cfg(test)]
    pub(crate) fn kept_ids(&self) -> Vec<Option<verbatim_protocol::peer::Id>> {
        let ancestry = self.now.iter().filter(|ancestry| ancestry.nodes.is_some());
        let places = ancestry.flat_map(|held| (1..held.entries().count()).map(|at| held.node(at)));
        places.map(|node| Some(node?.id())).collect()
    }

    /// The generation of the commit held, live or detached, for a dump.
    #[cfg(any(test, feature = "sim"))]
    #[must_use]
    pub fn generation(&self) -> Option<&Generation<Self>> {
        self.now.as_ref().map(|_| &self.generation)
    }

    /// The committed focus as an event's control, for a replay's test to
    /// speak about it as its announcement does.
    #[cfg(any(test, feature = "sim"))]
    #[must_use]
    pub fn focus_handle(&self) -> Option<FocusHandle> {
        self.handle()
    }

    /// Whether the committed focus's reader ended.
    #[cfg(any(test, feature = "sim"))]
    #[must_use]
    pub fn detached(&self) -> bool {
        (self.now.as_ref()).is_some_and(|ancestry| ancestry.nodes.is_none())
    }

    /// The late results kept for the committed focus, by slot.
    #[cfg(any(test, feature = "sim"))]
    #[must_use]
    pub fn late(&self) -> Vec<FocusSlot> {
        let nodes = self
            .now
            .iter()
            .filter_map(|ancestry| ancestry.nodes.as_ref());
        nodes.flat_map(|nodes| nodes.late.keys().copied()).collect()
    }

    /// The reader of the committed focus's node.
    pub(in crate::machinery) fn reader(&self) -> Option<PeerGeneration> {
        Some(self.node()?.control().node().object().of())
    }

    /// The API a dump walks the committed focus's top-level window through:
    /// that of the outermost ancestor in the top-level window, else the
    /// focus's, or its nearest ancestor's when the focus is a plain window.
    /// Only entries a walk reads count, each by the API Core read it
    /// through. `None` with no focus, or an ancestry of plain windows alone.
    pub(in crate::machinery) fn top_level_api(&self) -> Option<TopLevelApi> {
        let top = self.focused()?.window.top_level;
        let walked = |AncestryEntry { control, .. }: &AncestryEntry| {
            Some((TopLevelApi::of(control.api())?, control.window.handle))
        };
        let mut entries = self.entries().filter_map(walked);
        let first = entries.next();
        let outermost = entries.filter(|(_, handle)| *handle == top).last();
        outermost.or(first).map(|(api, _)| api)
    }

    /// The committed focus, as the control plane's focus report shows it,
    /// by the number of its commit: read only by the reducer's report, in
    /// its own step (the sealing check), so that no job keeps the number.
    pub(in crate::machinery) fn control_report(&self) -> Committed {
        let Some(ancestry) = &self.now else {
            return Committed::None;
        };
        let reported = ReportedAncestry {
            focus: ReportedFocus::of(&ancestry.focus.control),
            ancestors: (ancestry.entries().skip(1))
                .map(|entry| ReportedEntry::of(&entry.control))
                .collect(),
        };
        // The record's start is the first generation and each commit and
        // reattach the next, so the first commit reports 1, as the control
        // protocol's number has always counted.
        let number = self.generation.number(&SEAL).get() - 1;
        match ancestry.nodes {
            Some(_) => Committed::Live(number, reported),
            None => Committed::Detached(number, reported),
        }
    }

    /// The program names of the ancestry held, the focus's first, then each
    /// ancestor's, nearest first: the stack's application layers.
    pub(crate) fn app_names(&self) -> impl Iterator<Item = &AppName> {
        self.entries().map(|entry| entry.control.app())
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
        let node = self.node()?;
        match self.now.as_ref()?.reach()? {
            Reach::Watched(watched) => Some((node, watched.review.clone())),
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
        match self.watched(of) {
            Some(watched) => {
                watched.review = review;
                Ok(())
            }
            None => Err(review),
        }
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
