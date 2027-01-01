//! A focus held, then committed, detached and attached again.

use verbatim_model::Backend;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_protocol::peer::batch::Known;
use verbatim_protocol::peer::walk_answers::CrossingWalkEnd;
use verbatim_protocol::peer::{
    Cached, Identity, NodeApi, NodeRef, PeerGeneration, ProcessKey, ProcessRun,
};

use super::ancestry::{Ancestry, AncestryEntry, Kept, Nodes, Reach};
use super::kept_facts::{FocusCommit, FocusHandle, Held, Next, Place, Reattach, SoughtFocus, Walk};
use super::{Focus, SEAL};
use crate::control_behaviours::behaviours::Is;
use crate::features::FocusSlot;
use crate::machinery::commands_and_events::event_data::{Entered, Gained};
use crate::machinery::control::Reached;
use crate::machinery::focus::commit::{Commit, Lent, Level};
use crate::machinery::focus::rule_rounds::RuledControl;
use crate::machinery::focus::{Instance, WhichControl};
use crate::machinery::jobs::tickets::Ticket;
use crate::machinery::object::Control;

impl Focus {
    /// What the focus job walks a new focus's ancestry by: the stopping points
    /// of the ancestry held, however it was committed, as
    /// NVDA compares a new focus with whatever ancestors it holds (`api.py`
    /// 98 to 147).
    /// Each entry is given by its runtime id when its identity has one, and
    /// otherwise by the node kept for it, which a walk meets by NVDA's
    /// equality; an entry with neither stops no walk.
    pub(in crate::machinery::focus) fn held(&self) -> Walk {
        let (mut before, mut places) = (Vec::new(), Vec::new());
        for (place, entry) in self.entries().enumerate() {
            if let Some(stop) = self.known(place, entry) {
                before.push(stop);
                places.push(place);
            }
        }
        Walk {
            before,
            held: self.stamp(Held { places }),
        }
    }

    /// What a walk meets `entry` by, the one at `place`.
    fn known(&self, place: usize, entry: &AncestryEntry) -> Option<Known> {
        let by_id = entry.control.identity.as_ref().and_then(Identity::known);
        by_id.or_else(|| Some(Known::Node(self.now.as_ref()?.node(place)?.into())))
    }

    /// What a walk meets the committed focus by, while that is the one queued as `last`.
    pub(in crate::machinery::focus) fn known_as(&self, last: Instance) -> Option<Known> {
        let focus = &self.now.as_ref()?.focus;
        (focus.instance() == last).then(|| self.known(0, focus))?
    }

    /// The commit of `commit`, allowed only while the ancestry its walk was
    /// given is still the one held; otherwise the walk starts again. NVDA's
    /// walk makes no wait (`api.py` 98 to 147), so has no ancestry to go stale
    /// across; a walk here asks, and the ancestry can be committed again
    /// meanwhile. Allowed, it bumps the generation at once: the commit
    /// follows in the same step, with nothing between that can refuse it.
    pub(in crate::machinery::focus) fn next(
        &mut self,
        commit: &Commit<RuledControl>,
    ) -> Option<Next> {
        if !self.generation.still(&commit.held, &SEAL) {
            return None;
        }
        self.generation.bump(&SEAL);
        Some(Next(self.stamp(())))
    }

    /// The commit: `focus` replaces the committed focus, its ancestry joined to
    /// the held one at the entry the walk met, the held place `met`. A focus
    /// that is the same object keeps the late results; any other drops them,
    /// and every commit drops the old watch.
    pub(in crate::machinery::focus) fn commit(
        &mut self,
        next: Next,
        commit: Commit<RuledControl>,
        reach: Reach,
    ) -> Lent {
        let Commit {
            instance,
            focus,
            walked,
            met,
            end,
            held: _,
        } = commit;
        let Next(_bumped) = next;
        let focus = focus.into_control();
        let level = self.level(&focus, &walked, met, end);
        let entered = walked
            .iter()
            .enumerate()
            .rev()
            .map(|(nearest, (control, _))| {
                (
                    self.stamp(Place(nearest.saturating_add(1))),
                    Entered::new(control.presented(), control.shape()),
                    control.behaviours(),
                )
            });
        let entered = entered.collect();
        let handle = self.stamp(focus.held(reach.found()));
        let gained = (handle, Gained::new(focus.presented()), focus.behaviours());
        let new = |(control, node)| (AncestryEntry::new(self.instances.next(), control), node);
        let now = Ancestry::join(
            (AncestryEntry::new(instance, focus), reach),
            walked.into_iter().map(new).collect(),
            end == CrossingWalkEnd::Most,
            self.now.take().map(|held| *held),
            met,
        );
        let outermost = now.entries().last().unwrap_or(&now.focus).control.held(());
        self.now = Some(Box::new(now));
        Lent {
            gained,
            entered,
            level,
            outermost,
        }
    }

    /// NVDA's focus difference level for the commit of `focus`, whose walk took
    /// `walked` and met the ancestry held at `met`, ending at `end`, as far as
    /// the foreground steps need it:
    /// 1 when the walk met nothing and NVDA's chain would go on to the desktop,
    /// or the top-level window changed.
    fn level(
        &self,
        focus: &RuledControl,
        walked: &[(RuledControl, Kept)],
        met: Option<usize>,
        end: CrossingWalkEnd,
    ) -> Level {
        if met.is_some() {
            return Level::Deeper;
        }
        let last = walked
            .last()
            .map_or(focus.window(), |(control, _)| control.window());
        let to_desktop = match end {
            // Past the most, NVDA takes the desktop as the topmost ancestor
            // (`api.py` 111 to 118).
            CrossingWalkEnd::Exhausted
            | CrossingWalkEnd::Most
            | CrossingWalkEnd::ParentFailed { from: None, .. } => true,
            // The parent of a top-level window is the desktop.
            CrossingWalkEnd::ParentFailed { from: Some(_), .. } => last.handle == last.top_level,
            CrossingWalkEnd::Matched
            | CrossingWalkEnd::ProcessBoundary
            | CrossingWalkEnd::PlainFrom(_)
            | CrossingWalkEnd::Before(_) => false,
        };
        let Some(old) = &self.now else {
            return Level::One;
        };
        // NVDA compares the focus itself with the ancestry held before its
        // ancestors (`api.py` 111 to 142): one held is met at its own level,
        // 1 for the desktop alone. The walk compares only the ancestors.
        // TODO(port): so for a focus with an identity, too.
        let plain = focus.api() == NodeApi::Window && !focus.composed().has(Is::Desktop);
        let is_focus = |held: &AncestryEntry| held.control.is_same_as(focus);
        if plain && old.entries().any(is_focus) {
            return Level::Deeper;
        }
        if old.focus.control.window().top_level != focus.window().top_level {
            return Level::One;
        }
        // Whether NVDA's two chains, which each go on to the desktop, meet at
        // the top-level window both are in.
        let outermost = old.entries().last().unwrap_or(&old.focus);
        let below = outermost.control.window().handle != outermost.control.window().top_level;
        let meets = match (below, old.limited) {
            // It took the most ancestors below that window, so NVDA's had the
            // desktop next and never held the window.
            (true, true) => false,
            // It was cut at a process boundary below that window, which
            // NVDA's went on to: a new chain meets it there, unless that took
            // the most ancestors first.
            (true, false) => end != CrossingWalkEnd::Most,
            // It holds that window, which a walk to the desktop would have met.
            (false, _) => !to_desktop,
        };
        if meets { Level::Deeper } else { Level::One }
    }

    /// A focus about to be queued or executed.
    pub(in crate::machinery::focus) fn new_instance(&mut self) -> Instance {
        self.instances.next()
    }

    /// Which focus the committed one is, `None` before the first.
    pub(in crate::machinery) fn instance(&self) -> Option<Instance> {
        self.now.as_ref().map(|ancestry| ancestry.focus.instance())
    }

    /// Whether the committed focus is the control `which`, that very focus or
    /// another of the same control: of an MSAA caret event's, the one rule by which
    /// it runs.
    ///
    /// NVDA asks whether the object `is` its focus object, which a queued focus
    /// always becomes at its turn. Here one whose read fails is refused and
    /// the focus before it stays, so that focus, when it is the same control,
    /// answers for it; and any other never does.
    pub(in crate::machinery) fn is_control(&self, which: &WhichControl) -> bool {
        (self.now.as_ref()).is_some_and(|ancestry| ancestry.focus.which().is(which))
    }

    /// The commit held live, `None` before the first and while detached.
    pub(in crate::machinery) fn live_commit(&self) -> Option<FocusCommit> {
        self.now.as_ref()?.nodes.as_ref().map(|_| self.stamp(()))
    }

    /// Keeps `ticket` in `slot` of the committed focus, if `of` is still
    /// its commit, in the step of the ask; otherwise gives it back.
    pub(in crate::machinery) fn keep(
        &mut self,
        of: &FocusCommit,
        slot: FocusSlot,
        ticket: Ticket,
    ) -> Result<(), Ticket> {
        let nodes = self.of_mut(of).and_then(|held| held.nodes.as_mut());
        let Some(nodes) = nodes else {
            return Err(ticket);
        };
        nodes.late.insert(slot, ticket);
        Ok(())
    }

    /// The commit held detached, by its focus's window, when that window is
    /// served by `run`, with the API that its focus was read by, whose identity
    /// alone tells whether another read is of the same control.
    pub(in crate::machinery) fn detached_on(
        &self,
        run: ProcessRun,
    ) -> Option<(FocusHandle, Backend)> {
        let detached = (self.now.as_ref()).filter(|ancestry| ancestry.nodes.is_none());
        let focus = &detached?.focus.control;
        let ids = focus.identity.as_ref().and_then(Identity::event_ids);
        let api = ids.map_or(Backend::Uia, |_| Backend::Msaa);
        (focus.window().process.key() == Some(ProcessKey::Run(run)))
            .then(|| (self.stamp(focus.held(Reached::NoNode)), api))
    }

    /// The reattach of the commit `detached`, allowed while it is still the
    /// detached one held, the rewrite's own rule. Allowed, it bumps the generation and takes the detached ancestry,
    /// which the token carries to [`Focus::reattach`] in the same step; the
    /// watch made between reads no focus.
    pub(in crate::machinery::focus) fn next_reattach(
        &mut self,
        detached: &FocusHandle,
    ) -> Option<Reattach> {
        let still = self.generation.still(detached, &SEAL);
        let ancestry = (self.now).take_if(|ancestry| still && ancestry.nodes.is_none())?;
        self.generation.bump(&SEAL);
        Some(Reattach {
            at: self.stamp(()),
            ancestry,
        })
    }

    /// The detached focus becomes live as `reattach` allowed, reached by
    /// `reach`; its ancestors keep no node, its review position starts
    /// unset and it has no late results, as after a detach.
    pub(in crate::machinery::focus) fn reattach(&mut self, reattach: Reattach, reach: Reach) {
        let Reattach {
            at: _,
            mut ancestry,
        } = reattach;
        ancestry.nodes = Some(Nodes::reattached(reach));
        self.now = Some(ancestry);
    }

    /// Whether `sought` is still the focus held, its node not found.
    pub(in crate::machinery::focus) fn still_sought(&self, sought: &SoughtFocus) -> bool {
        let reach = self.of(sought).and_then(Ancestry::reach);
        matches!(reach, Some(Reach::Unanswered(_)))
    }

    /// The committed focus, when its node is still to be found and no search
    /// for it is out.
    pub(in crate::machinery::focus) fn to_search(&self) -> Option<SoughtFocus> {
        match self.now.as_ref()?.reach()? {
            Reach::Unanswered(None) => self.handle()?.sought(),
            Reach::Unanswered(Some(_)) | Reach::Watched(_) | Reach::Unfound => None,
        }
    }

    /// `search` is out for the focus's node, or none is any more; the ticket of
    /// the one that was. A focus whose node is not sought drops `search`.
    pub(in crate::machinery::focus) fn searched_by(
        &mut self,
        search: Option<Ticket>,
    ) -> Option<Ticket> {
        match self.reach_mut()? {
            Reach::Unanswered(held) => std::mem::replace(held, search),
            Reach::Watched(_) | Reach::Unfound => None,
        }
    }

    /// Whether the committed focus's node was found, to change, `None` while it
    /// is detached.
    fn reach_mut(&mut self) -> Option<&mut Reach> {
        Some(&mut self.now.as_mut()?.nodes.as_mut()?.reach)
    }

    /// The search for the focus's node ended with `reach`, in the step that
    /// [`Self::still_sought`] allowed it. It is the same commit, so nothing
    /// held about it goes stale.
    pub(in crate::machinery::focus) fn sought_ends(&mut self, reach: Reach) {
        if let Some(held) = self.reach_mut() {
            *held = reach;
        }
    }

    /// The reader `ended` ended: a focus whose ancestry holds a node it kept,
    /// the focus's or an ancestor's, keeps its ancestry, and drops every node,
    /// its watch and its late results. Every reference a live ancestry holds is
    /// of one run of one outpost: a walk never crosses a process, and a
    /// run's end runs in turn before any later run is served.
    pub(in crate::machinery) fn ended(&mut self, ended: PeerGeneration) {
        let nodes = (self.now.as_ref()).and_then(|ancestry| ancestry.nodes.as_ref());
        let of = |node: &NodeRef| node.object().of() == ended;
        let holds = nodes.is_some_and(|nodes| nodes.each().flatten().any(of));
        if holds {
            self.detach();
        }
    }

    /// The live focus keeps its ancestry and drops every node, its watch and
    /// its late results. It writes no new focus, so its generation stays.
    pub(in crate::machinery) fn detach(&mut self) {
        if let Some(ancestry) = &mut self.now {
            ancestry.nodes = None;
        }
    }

    /// Whether the element `identity`, told with the values `cached`, is the
    /// committed focus and reads as it did: its role and its name. File
    /// Explorer gives a new item the runtime id of one it destroyed, so the id
    /// alone does not tell (`books/dev/src/reference/uia-bugs.md`, "File Explorer reuses a
    /// destroyed element's runtime ID").
    pub(in crate::machinery) fn reads_as(&self, identity: &Identity, cached: &Cached) -> bool {
        let Some(read) = self.focused().map(|focus| &focus.read) else {
            return false;
        };
        let role = read
            .role()
            .map(|role| role.copied().map(PropertyValue::Role));
        let name = read
            .name()
            .map(|name| name.cloned().map(PropertyValue::Text));
        let same = |id, held: Option<_>| {
            let told = cached.answer(id).and_then(|told| told.value.clone().ok());
            held.is_some() && told == held
        };
        self.is_focus(Some(identity))
            && same(PropertyId::Role, role.ok())
            && same(PropertyId::Name, name.ok())
    }

    /// Whether a focus read as `control` repeats the committed one, queued as `last` and
    /// on the same control: whether both read the same ([`Control::reads_the_same`]).
    /// One detached or whose node was not found is repeated by none, since a new commit
    /// gives it its node.
    pub(in crate::machinery::focus) fn is_repeated(
        &self,
        last: Instance,
        control: &Control,
    ) -> bool {
        self.now
            .as_ref()
            .is_some_and(|held| held.is_repeated(last, control))
    }

    /// Whether the focus `instance`, read as `control`, repeats the committed one
    /// ([`Self::is_repeated`]). If so, in this step, that one stands for it, as NVDA
    /// makes the later object its focus, so a third focus is compared with what it kept.
    pub(in crate::machinery::focus) fn repeated(
        &mut self,
        last: Instance,
        (instance, control): (Instance, &Control),
    ) -> bool {
        let Some(held) = self.now.as_mut() else {
            return false;
        };
        let same = held.is_repeated(last, control);
        if same {
            held.repeated_as(instance);
        }
        same
    }

    /// Whether `identity` is the committed focus's, by NVDA's `==`.
    pub(in crate::machinery) fn is_focus(&self, identity: Option<&Identity>) -> bool {
        let held = self.focused().and_then(|focus| focus.identity.as_ref());
        Identity::same(held, identity)
    }
}
