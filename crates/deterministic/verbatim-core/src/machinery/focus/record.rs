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

use verbatim_control_protocol::{CommittedFocus, FocusAncestry};
use verbatim_model::{UtteranceId, WindowHandle};
use verbatim_protocol::peer::{Identity, PeerGeneration};

use super::WatchPump;
use super::finding::CaretFocus;
use super::foreground_object::Foreground;
use super::instance::{Instance, Instances, WhichControl};
use super::rule_rounds::{RuledControl, ToRule};
use super::still_current::{AsOf, FactOwner, Generation};
use super::subject::Subject;
use crate::control_behaviours::behaviours::Composed;
use crate::core::{Core, NotSend};
#[cfg(any(test, feature = "sim"))]
use crate::features::FocusSlot;
use crate::features::announcement::Reported;
use crate::features::{FailedReads, FocusRead, FocusReadFields};
use crate::machinery::commands_and_events::commands::AncestryNode;
use crate::machinery::commands_and_events::speech::Utterances;
use crate::machinery::control::{ControlRef, Reached};
use crate::machinery::dump::TopLevelApi;
use crate::machinery::settings_apps_and_rules::settings::AppName;
use crate::machinery::text::HeldRange;

use ancestry::Ancestry;
pub(crate) use ancestry::AncestryEntry;
#[cfg(test)]
pub(crate) use ancestry::EntryFields;
pub(super) use ancestry::{Kept, Reach, Watched};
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
    pub(crate) fn focused(&self) -> Option<&RuledControl> {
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
    pub(in crate::machinery) fn mark(&self, focus: &FocusHandle) -> Option<Subject> {
        let item = focus.control().menu_item().cloned();
        let subject = Subject::new(self.which(focus), item);
        Some(subject).filter(|subject| self.current(subject))
    }

    /// Which control `focus` is of: the object of its commit while that is held,
    /// else its identity alone.
    pub(in crate::machinery) fn which(&self, focus: &FocusHandle) -> WhichControl {
        let identity = focus.control().identity().cloned();
        match self.entry(&focus.at()) {
            Some(entry) => WhichControl::object(entry.instance(), identity),
            None => WhichControl::told(identity),
        }
    }

    /// The focus utterances whose subject the ancestry just committed no longer
    /// holds, NVDA's `_checkIfValid` (`eventHandler.py` 208 to 218): one is
    /// current while its control is the focus or one of its ancestors, or is
    /// an item of the menu focused, or is the foreground object, NVDA's
    /// `isForegroundObject` (`eventHandler.py` 240 to 242), judged before
    /// the commit's foreground steps write it, as NVDA's removal runs before
    /// `setForegroundObject`.
    pub(in crate::machinery) fn expired(
        &self,
        utterances: &Utterances,
        foreground: &Foreground,
    ) -> Vec<UtteranceId> {
        utterances.expired(|subject| self.current(subject) || foreground.is(subject.which()))
    }

    /// Whether a focus utterance's subject is current: its control is the
    /// focus or an ancestor (`eventHandler.py` 229 to 232 and 237 to 238), or an
    /// item of the menu that is the focus ([`Subject::is_item_of`]).
    fn current(&self, subject: &Subject) -> bool {
        let is = |entry: &AncestryEntry| entry.which().is(subject.which());
        self.entries().any(is)
            || self
                .focused()
                .is_some_and(|focus| subject.is_item_of(focus))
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

    /// The entries of the ancestry held, the focus first, then each ancestor,
    /// nearest first, also after its reader ended.
    fn entries(&self) -> impl Iterator<Item = &AncestryEntry> {
        self.now.iter().flat_map(|ancestry| ancestry.entries())
    }

    /// The control in the ancestry held now, the focus or an ancestor, that `identity`
    /// names, by its rules, the nearest where two are one; `None` when none is.
    pub(in crate::machinery) fn held_that_is(
        &self,
        identity: Option<&Identity>,
    ) -> Option<&RuledControl> {
        let mut controls = self.entries().map(|entry| &entry.control);
        controls.find(|control| Identity::same(control.identity.as_ref(), identity))
    }

    /// The control `which` in the ancestry held now: the entry that is that very
    /// object, else the nearest of its identity; `None` when none is.
    pub(in crate::machinery) fn find(&self, which: &WhichControl) -> Option<AncestryNode> {
        let object = |entry: &AncestryEntry| which.is_object(entry.instance());
        let place = (self.entries().position(object))
            .or_else(|| self.entries().position(|entry| entry.which().is(which)))?;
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
        Some(self.entries().nth(1)?.control.window().handle)
    }

    /// The entry a walk given the ancestry `held` met at `met`, `None` once
    /// another ancestry is held: the commit of that walk is then refused.
    pub(super) fn entry_met(
        &self,
        held: &AsOf<Self, Held>,
        met: Option<usize>,
    ) -> Option<&AncestryEntry> {
        self.entries_met(held, met).next()
    }

    /// The same entry and each above it, nearest first.
    pub(super) fn entries_met(
        &self,
        held: &AsOf<Self, Held>,
        met: Option<usize>,
    ) -> impl Iterator<Item = &AncestryEntry> {
        let entries = met.and_then(|met| Some(self.of(held)?.entries().skip(met)));
        entries.into_iter().flatten()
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
        let composed = self.entries().map(|entry| entry.control.composed());
        nodes.zip(composed).collect()
    }

    /// The control the ancestry entry `at` names as it is to be judged and held, `now`
    /// changing what it last read as, and which reads failed. `None` once its
    /// commit is no longer held. A property whose read
    /// failed keeps what it was last read as; the change is said by the failure.
    pub(in crate::machinery) fn read_again(
        &self,
        at: &AsOf<Self, Place>,
        now: impl FnOnce(&mut FocusReadFields),
    ) -> Option<(ToRule, FailedReads)> {
        let control = &self.entry(at)?.control;
        let mut fields = control.read.copied();
        now(&mut fields);
        let (now, failed) = FocusRead::new(fields).or_held(&control.read);
        Some((control.read_as(control.reading(now)), failed))
    }

    /// Writes the ancestry entry `at` names as it was read again and judged. `None` once
    /// its commit is no longer held. This is the one write of it after the
    /// commit.
    pub(in crate::machinery) fn write(
        &mut self,
        at: &AsOf<Self, Place>,
        control: RuledControl,
    ) -> Option<()> {
        self.entry_mut(at)?.control = control;
        Some(())
    }

    /// Writes `text` as the text that describes the dialog the ancestry entry `at`
    /// names; `None` drops the one held, as its own description was read. Answers
    /// `None` once its commit is no longer held.
    pub(in crate::machinery) fn write_text(
        &mut self,
        at: &AsOf<Self, Place>,
        text: Option<String>,
    ) -> Option<()> {
        self.entry_mut(at)?.control.set_text(text);
        Some(())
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
    /// record whole: its identity, window, program, read, a dialog's text, what
    /// its place read, behaviours and what was said of it, the read and the last
    /// three as their `Debug` text.
    #[cfg(test)]
    pub(crate) fn ancestry_fields(&self) -> Vec<EntryFields> {
        self.entries()
            .map(|entry| EntryFields {
                identity: entry.control.identity.as_ref().map(|it| format!("{it:?}")),
                window: entry.control.window().handle.get(),
                app: format!("{:?}", entry.control.app()),
                read: format!("{:?}", entry.control.read),
                text: entry.control.text.clone(),
                placed: format!("{:?}", entry.control.placed),
                composed: format!("{:?}", entry.control.composed()),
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
        let top = self.focused()?.window().top_level;
        let walked = |AncestryEntry { control, .. }: &AncestryEntry| {
            Some((TopLevelApi::of(control.api())?, control.window().handle))
        };
        let mut entries = self.entries().filter_map(walked);
        let first = entries.next();
        let outermost = entries.filter(|(_, handle)| *handle == top).last();
        outermost.or(first).map(|(api, _)| api)
    }

    /// The committed focus, as the control plane's focus report shows it,
    /// by the number of its commit: read only by the reducer's report, in
    /// its own step (the sealing check), so that no job keeps the number.
    pub(in crate::machinery) fn control_report(&self) -> CommittedFocus {
        let Some(ancestry) = &self.now else {
            return CommittedFocus::None;
        };
        let reported = FocusAncestry {
            focus: Box::new(ancestry::entry_report(&ancestry.focus.control)),
            ancestors: (ancestry.entries().skip(1))
                .map(|entry| ancestry::entry_report(&entry.control))
                .collect(),
        };
        // The record's start is the first generation and each commit and
        // reattach the next, so the first commit reports 1, as the control
        // protocol's number has always counted.
        let commit = self.generation.number(&SEAL).get() - 1;
        match ancestry.nodes {
            Some(_) => CommittedFocus::Live {
                commit,
                ancestry: reported,
            },
            None => CommittedFocus::Detached {
                commit,
                ancestry: reported,
            },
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

    use super::{AncestryEntry, Focus, Place, Reach};
    use crate::machinery::commands_and_events::commands::AncestryNode;
    use crate::machinery::focus::WhichControl;
    use crate::machinery::focus::commit::fixture_commit;
    use crate::machinery::settings_apps_and_rules::rules::Generation;

    /// A walk's ancestry is the commit's it was held from: a commit made since
    /// refuses it, so the job walks again.
    #[test]
    fn a_commit_refuses_an_ancestry_held_before_the_last_commit() {
        let one = |focus: &mut Focus| {
            fixture_commit(
                (focus, crate::tests::OWN, &Generation::none()),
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

    /// Of two entries of one identity, a control is found as the entry that is
    /// its very object, and as the nearest once neither is.
    #[test]
    fn a_control_is_found_as_its_own_object_before_another_of_its_identity() {
        let window = || (NodeApi::Window, fixtures::window(1));
        let mut focus = Focus::default();
        let commit = fixture_commit(
            (&mut focus, crate::tests::OWN, &Generation::none()),
            window(),
            vec![window(), window()],
        );
        let next = focus.next(&commit).expect("its ancestry is the one held");
        let _lent = focus.commit(next, commit, Reach::Unfound);
        let place = |found: Option<AncestryNode>| match found.expect("an entry") {
            AncestryNode::Focus(_) => 0,
            AncestryNode::Ancestor(at) => at.place(),
        };
        for at in 0..3 {
            let entry = focus.entry(&focus.stamp(Place(at)));
            let which = entry.map(AncestryEntry::which).expect("an entry");
            assert_eq!(place(focus.find(&which)), at);
        }
        let identity = focus.focused().expect("a focus").identity.clone();
        assert_eq!(place(focus.find(&WhichControl::told(identity))), 0);
    }
}
