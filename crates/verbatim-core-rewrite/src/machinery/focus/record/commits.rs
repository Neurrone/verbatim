//! A focus held, then committed, detached and attached again.

use std::collections::BTreeMap;
use std::iter;

use verbatim_model::Backend;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_protocol::peer::batch::Known;
use verbatim_protocol::peer::step::Found;
use verbatim_protocol::peer::walk_answers::CrossingWalkEnd;
use verbatim_protocol::peer::{
    Cached, Identity, NodeApi, NodeRef, NodeWindow, PeerGeneration, ProcessKey, ProcessRun,
};

use super::ancestry::{AncestryEntry, HeldAncestry};
use super::kept_facts::{
    CaretFocus, CaretNode, FocusCommit, Handled, Held, Next, Place, Reattach, SoughtFocus, Walk,
};
use super::{Ancestry, Focus, Kept, Live, Now, Reach, SEAL};
use crate::features::FocusSlot;
use crate::machinery::as_of::AsOf;
use crate::machinery::focus::{Commit, Instance, Lent, Level};
use crate::machinery::tickets::Ticket;
use crate::machinery::what::{Entered, Gained};

impl Focus {
    /// What the focus job walks a new focus's ancestry by: the stopping points
    /// of the ancestry held, however it was committed, as
    /// NVDA compares a new focus with whatever ancestors it holds (`api.py`
    /// 98 to 147).
    /// Each entry is given by its runtime id when its identity has one, and
    /// otherwise by the node kept for it, which a walk meets by NVDA's
    /// equality; an entry with neither stops no walk.
    pub(in crate::machinery::focus) fn held(&self) -> Walk {
        let mut before = Vec::new();
        let mut places = Vec::new();
        let mut stop = |place: usize, entry: &AncestryEntry, node: Option<&NodeRef>| {
            let by_id = entry.identity.as_ref().and_then(Identity::known);
            if let Some(stop) = by_id.or_else(|| node.map(|node| Known::Node(node.into()))) {
                before.push(stop);
                places.push(place);
            }
        };
        match &self.now {
            Now::Starting => {}
            Now::Live(live) => {
                let node = match &live.reach {
                    Reach::Watched { node, .. } => Some(node),
                    Reach::Unfound | Reach::Unanswered(_) => None,
                };
                stop(0, &live.ancestry.focus, node);
                for (place, (entry, kept)) in (1..).zip(&live.ancestry.ancestors) {
                    let node = match kept {
                        Kept::Node(node) => Some(node),
                        Kept::Unkept => None,
                    };
                    stop(place, entry, node);
                }
            }
            Now::Detached(ancestry) => {
                stop(0, &ancestry.focus, None);
                for (place, (entry, ())) in (1..).zip(&ancestry.ancestors) {
                    stop(place, entry, None);
                }
            }
        }
        Walk {
            before,
            held: self.stamp(Held { places }),
        }
    }

    /// The commit of `commit`, allowed only while the ancestry its walk was
    /// given is still the one held; otherwise the walk starts again. NVDA's
    /// walk makes no wait (`api.py` 98 to 147), so has no ancestry to go stale
    /// across; a walk here asks, and the ancestry can be committed again
    /// meanwhile. Allowed, it bumps the generation at once: the commit
    /// follows in the same step, with nothing between that can refuse it.
    pub(in crate::machinery::focus) fn next(&mut self, commit: &Commit) -> Option<Next> {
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
        commit: Commit,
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
        let level = self.level(&focus, &walked, met, end);
        let held = std::mem::replace(&mut self.now, Now::Starting);
        let (held, late) = match held {
            Now::Starting => (None, BTreeMap::new()),
            Now::Live(live) => {
                let Live {
                    ancestry,
                    late,
                    reach,
                    ..
                } = *live;
                let same = match (&ancestry.focus.identity, &focus.identity) {
                    (Some(held), Some(new)) => held.is(new),
                    _ => false,
                };
                // The old focus's node, its watch dropped, stays its entry's
                // if the new ancestry keeps it.
                let node = match reach {
                    Reach::Watched { node, .. } => Kept::Node(node),
                    Reach::Unfound | Reach::Unanswered(_) => Kept::Unkept,
                };
                let limited = ancestry.limited;
                let entries = iter::once((ancestry.focus, node)).chain(ancestry.ancestors);
                let mut late = if same { late } else { BTreeMap::new() };
                late.retain(|slot, _| slot.outlives_a_repeat());
                (Some((entries.collect::<Vec<_>>(), limited)), late)
            }
            Now::Detached(ancestry) => {
                let limited = ancestry.limited;
                let ancestors = ancestry.ancestors.into_iter();
                let entries = iter::once(ancestry.focus).chain(ancestors.map(|(entry, ())| entry));
                let entries = entries.map(|entry| (entry, Kept::Unkept));
                (Some((entries.collect(), limited)), BTreeMap::new())
            }
        };
        let entered = walked
            .iter()
            .enumerate()
            .rev()
            .map(|(nearest, (entry, _))| {
                let at = self.stamp(Place(nearest.saturating_add(1)));
                let behaviours = entry.composed.behaviours();
                (
                    at,
                    Entered::new(entry.presented(), entry.shape()),
                    behaviours,
                )
            });
        let entered = entered.collect();
        let node = reach.handled(&focus.window);
        let identity = focus.identity.clone();
        let handle = self.stamp(Handled { identity, node });
        let gained = (
            handle,
            Gained::new(focus.presented()),
            focus.composed.behaviours(),
        );
        let mut ancestors = walked;
        let limited = if let (Some((held, limited)), Some(met)) = (held, met) {
            // A focus that was itself in the ancestry held is met first, and
            // NVDA's walk goes no further.
            let was_held = |(entry, _): &(AncestryEntry, Kept)| entry.is_same_as(&focus);
            let met_again = !held.iter().any(was_held);
            let mut kept = held.into_iter().skip(met);
            ancestors.extend(kept.next().map(|(mut entry, node)| {
                entry.met_again |= met_again;
                (entry, node)
            }));
            ancestors.extend(kept);
            limited
        } else {
            end == CrossingWalkEnd::Most
        };
        let outermost = ancestors.last().map_or(&focus, |(entry, _)| entry);
        let outermost = (outermost.identity.clone(), outermost.window.clone());
        self.now = Now::Live(Box::new(Live {
            ancestry: Ancestry {
                instance,
                focus,
                ancestors,
                limited,
            },
            reach,
            late,
        }));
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
        focus: &AncestryEntry,
        walked: &[(AncestryEntry, Kept)],
        met: Option<usize>,
        end: CrossingWalkEnd,
    ) -> Level {
        if met.is_some() {
            return Level::Deeper;
        }
        let last = walked
            .last()
            .map_or(&focus.window, |(entry, _)| &entry.window);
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
            | CrossingWalkEnd::Msaa(_)
            | CrossingWalkEnd::Before(_) => false,
        };
        let Some(old) = self.ancestry() else {
            return Level::One;
        };
        // NVDA compares the focus itself with the ancestry held before its
        // ancestors (`api.py` 111 to 142): one held is met at its own level,
        // 1 for the desktop alone. The walk compares only the ancestors.
        // TODO(port): so for a focus with an identity, too.
        let is_focus = |held: &AncestryEntry| held.is_plain_window(focus.api, &focus.window);
        if !focus.is_desktop() && old.entries().any(is_focus) {
            return Level::Deeper;
        }
        if old.focus().window.top_level != focus.window.top_level {
            return Level::One;
        }
        // Whether NVDA's two chains, which each go on to the desktop, meet at
        // the top-level window both are in.
        let outermost = old.entries().last().unwrap_or(old.focus());
        let below = outermost.window.handle != outermost.window.top_level;
        let meets = match (below, old.limited()) {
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
    pub(in crate::machinery) fn new_instance(&mut self) -> Instance {
        self.instances.next()
    }

    /// Which focus the committed one is, `None` before the first.
    pub(in crate::machinery) fn instance(&self) -> Option<Instance> {
        self.ancestry().map(HeldAncestry::instance)
    }

    /// Whether the committed focus is the control queued as `instance` and
    /// then read as `identity`: that very focus, or another of the same
    /// control.
    pub(in crate::machinery) fn is_control(
        &self,
        instance: Instance,
        identity: Option<&Identity>,
    ) -> bool {
        self.instance() == Some(instance) || self.is_focus(identity)
    }

    /// The commit held live, `None` before the first and while detached.
    pub(in crate::machinery) fn live_commit(&self) -> Option<FocusCommit> {
        match &self.now {
            Now::Live(_) => Some(self.stamp(())),
            Now::Starting | Now::Detached(_) => None,
        }
    }

    /// Keeps `ticket` in `slot` of the committed focus, if `of` is still
    /// its commit, in the step of the ask; otherwise gives it back.
    pub(in crate::machinery) fn keep(
        &mut self,
        of: &FocusCommit,
        slot: FocusSlot,
        ticket: Ticket,
    ) -> Result<(), Ticket> {
        let still = self.generation.still(of, &SEAL);
        match &mut self.now {
            Now::Live(live) if still => {
                live.late.insert(slot, ticket);
                Ok(())
            }
            Now::Live(_) | Now::Starting | Now::Detached(_) => Err(ticket),
        }
    }

    /// The commit held detached, by its focus's window, when that window is
    /// served by `run`, with the API that its focus was read by, whose identity
    /// alone tells whether another read is of the same control.
    pub(in crate::machinery) fn detached_on(
        &self,
        run: ProcessRun,
    ) -> Option<(AsOf<Self, NodeWindow>, Backend)> {
        let Now::Detached(ancestry) = &self.now else {
            return None;
        };
        let window = &ancestry.focus.window;
        let ids = ancestry
            .focus
            .identity
            .as_ref()
            .and_then(Identity::event_ids);
        let api = ids.map_or(Backend::Uia, |_| Backend::Msaa);
        (window.process.key() == Some(ProcessKey::Run(run)))
            .then(|| (self.stamp(window.clone()), api))
    }

    /// The reattach of the commit `detached`, allowed while it is still the
    /// detached one held and its focus is `identity`, the rewrite's own
    /// rule. Allowed, it bumps the generation and takes the detached ancestry,
    /// which the token carries to [`Focus::reattach`] in the same step; the
    /// watch made between reads no focus.
    pub(in crate::machinery::focus) fn next_reattach(
        &mut self,
        detached: &AsOf<Self, NodeWindow>,
        identity: Option<&Identity>,
    ) -> Option<Reattach> {
        let still = self.generation.still(detached, &SEAL);
        match std::mem::replace(&mut self.now, Now::Starting) {
            Now::Detached(ancestry)
                if still
                    && ancestry
                        .focus
                        .identity
                        .as_ref()
                        .is_some_and(|held| identity.is_some_and(|read| held.is(read))) =>
            {
                self.generation.bump(&SEAL);
                Some(Reattach {
                    at: self.stamp(()),
                    ancestry,
                })
            }
            now @ (Now::Starting | Now::Live(_) | Now::Detached(_)) => {
                self.now = now;
                None
            }
        }
    }

    /// The detached focus becomes live as `reattach` allowed, reached by
    /// `reach`; its ancestors keep no node, its review position starts
    /// unset and it has no late results, as after a detach.
    pub(in crate::machinery::focus) fn reattach(&mut self, reattach: Reattach, reach: Reach) {
        let Reattach { at: _, ancestry } = reattach;
        let ancestry = *ancestry;
        let ancestors = ancestry.ancestors.into_iter();
        self.now = Now::Live(Box::new(Live {
            ancestry: Ancestry {
                instance: ancestry.instance,
                focus: ancestry.focus,
                ancestors: ancestors.map(|(entry, ())| (entry, Kept::Unkept)).collect(),
                limited: ancestry.limited,
            },
            reach,
            late: BTreeMap::new(),
        }));
    }

    /// Whether `sought` is still the focus held, its node not found.
    pub(in crate::machinery::focus) fn still_sought(&self, sought: &SoughtFocus) -> bool {
        self.generation.still(sought, &SEAL) && self.is_sought()
    }

    /// Whether the committed focus's node is still to be found, its program
    /// having stopped answering.
    fn is_sought(&self) -> bool {
        matches!(&self.now, Now::Live(live) if matches!(live.reach, Reach::Unanswered(_)))
    }

    /// The committed focus, when its node is still to be found and no search
    /// for it is out.
    pub(in crate::machinery::focus) fn to_search(&self) -> Option<SoughtFocus> {
        let node = self.caret_focus().map(CaretFocus::into_node);
        match (&self.now, node) {
            (Now::Live(live), Some(CaretNode::Sought(sought)))
                if matches!(live.reach, Reach::Unanswered(None)) =>
            {
                Some(sought)
            }
            _ => None,
        }
    }

    /// `search` is out for the focus's node, or none is any more; the ticket of
    /// the one that was. A focus whose node is not sought drops `search`.
    pub(in crate::machinery::focus) fn searched_by(
        &mut self,
        search: Option<Ticket>,
    ) -> Option<Ticket> {
        match &mut self.now {
            Now::Live(live) => match &mut live.reach {
                Reach::Unanswered(held) => std::mem::replace(held, search),
                Reach::Watched { .. } | Reach::Unfound => None,
            },
            Now::Starting | Now::Detached(_) => None,
        }
    }

    /// The search for the focus's node ended with `reach`, in the step that
    /// [`Self::still_sought`] allowed it. It is the same commit, so nothing
    /// held about it goes stale.
    pub(in crate::machinery::focus) fn sought_ends(&mut self, reach: Reach) {
        if let Now::Live(live) = &mut self.now {
            live.reach = reach;
        }
    }

    /// The reader `ended` ended: a focus whose ancestry holds a node it kept,
    /// the focus's or an ancestor's, keeps its ancestry, and drops every node,
    /// its watch and its late results. Every reference a live ancestry holds is
    /// of one run of one outpost: a walk never crosses a process, and a
    /// run's end runs in turn before any later run is served.
    pub(in crate::machinery) fn ended(&mut self, ended: PeerGeneration) {
        if self.holds_of(ended) {
            self.detach();
        }
    }

    /// The live focus keeps its ancestry and drops every node, its watch and
    /// its late results. It writes no new focus, so its generation stays.
    pub(in crate::machinery) fn detach(&mut self) {
        self.now = match std::mem::replace(&mut self.now, Now::Starting) {
            Now::Live(live) => {
                let Live { ancestry, .. } = *live;
                let ancestors = ancestry.ancestors.into_iter();
                Now::Detached(Box::new(Ancestry {
                    instance: ancestry.instance,
                    focus: ancestry.focus,
                    ancestors: ancestors.map(|(entry, _kept)| (entry, ())).collect(),
                    limited: ancestry.limited,
                }))
            }
            // A focus with no node to drop stays as it is.
            now @ (Now::Starting | Now::Detached(_)) => now,
        };
    }

    /// Whether `object`, just read, is the committed focus: by NVDA's `==`,
    /// or, for a plain window, which has no identity, by its handle.
    pub(in crate::machinery) fn is_object<S>(&self, object: &Found<S>) -> bool {
        let api = NodeApi::of_held(&object.node);
        let held = self.ancestry().map(HeldAncestry::focus);
        self.is_focus(object.identity.as_ref())
            || held.is_some_and(|held| held.is_plain_window(api, &object.window))
    }

    /// Whether the element `identity`, told with the values `cached`, is the
    /// committed focus and reads as it did: its role and its name. File
    /// Explorer gives a new item the runtime id of one it destroyed, so the id
    /// alone does not tell (`books/dev/src/reference/uia-bugs.md`, "File Explorer reuses a
    /// destroyed element's runtime ID").
    pub(in crate::machinery) fn reads_as(&self, identity: &Identity, cached: &Cached) -> bool {
        let Some(ancestry) = self.ancestry() else {
            return false;
        };
        let read = &ancestry.focus().read;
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

    /// Whether `identity` is the committed focus's, by NVDA's `==`.
    pub(in crate::machinery) fn is_focus(&self, identity: Option<&Identity>) -> bool {
        let held = self
            .ancestry()
            .and_then(|ancestry| ancestry.focus().identity.as_ref());
        matches!((held, identity), (Some(held), Some(kept)) if held.is(kept))
    }
}
