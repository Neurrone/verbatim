//! A focus held, then committed, detached and attached again.

use std::collections::BTreeMap;
use std::iter;

use verbatim_protocol::peer::batch::Known;
use verbatim_protocol::peer::walk_answers::CrossingWalkEnd;
use verbatim_protocol::peer::{
    Identity, NodeRef, NodeWindow, PeerGeneration, ProcessKey, ProcessRun,
};

use super::ancestry::AncestryEntry;
use super::kept_facts::{FocusCommit, Handled, Held, Next, Place, Reattach, Walk};
use super::{Ancestry, Focus, Kept, Live, Now, Reach, SEAL};
use crate::features::FocusSlot;
use crate::machinery::as_of::AsOf;
use crate::machinery::focus::{Commit, Lent, Level};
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
                    Reach::Unfound => None,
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
                    Reach::Unfound => Kept::Unkept,
                };
                let entries = iter::once((ancestry.focus, node)).chain(ancestry.ancestors);
                let mut late = if same { late } else { BTreeMap::new() };
                late.retain(|slot, _| slot.outlives_a_repeat());
                (Some(entries.collect::<Vec<_>>()), late)
            }
            Now::Detached(ancestry) => {
                let ancestors = ancestry.ancestors.into_iter();
                let entries = iter::once(ancestry.focus).chain(ancestors.map(|(entry, ())| entry));
                let entries = entries.map(|entry| (entry, Kept::Unkept));
                (Some(entries.collect()), BTreeMap::new())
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
        let node = match &reach {
            Reach::Watched { node, .. } => Some(node.clone()),
            Reach::Unfound => None,
        };
        let identity = focus.identity.clone();
        let handle = self.stamp(Handled { identity, node });
        let gained = (
            handle,
            Gained::new(focus.presented()),
            focus.composed.behaviours(),
        );
        let mut ancestors = walked;
        if let (Some(held), Some(met)) = (held, met) {
            ancestors.extend(held.into_iter().skip(met));
        }
        let outermost = ancestors.last().map_or(&focus, |(entry, _)| entry);
        let outermost = (outermost.identity.clone(), outermost.window.clone());
        self.now = Now::Live(Box::new(Live {
            ancestry: Ancestry { focus, ancestors },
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

    /// NVDA's focus difference level for the commit of `focus`, whose walk
    /// took `walked` and met the ancestry held at `met`, ending at `end`, as
    /// far as the foreground steps need it (`docs/design/live-focus.md`,
    /// section 6.4, step 1): 1 when the walk met nothing and NVDA's chain
    /// would go on to the desktop, or the top-level window changed.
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
            CrossingWalkEnd::Exhausted | CrossingWalkEnd::ParentFailed { from: None, .. } => true,
            // The parent of a top-level window is the desktop.
            CrossingWalkEnd::ParentFailed { from: Some(_), .. } => last.handle == last.top_level,
            // Past the most, NVDA's chain goes on, as from a plain window.
            CrossingWalkEnd::Most
            | CrossingWalkEnd::Matched
            | CrossingWalkEnd::ProcessBoundary
            | CrossingWalkEnd::PlainFrom(_)
            | CrossingWalkEnd::Msaa(_)
            | CrossingWalkEnd::Before(_) => false,
        };
        let old = self.ancestry().map(|ancestry| {
            let outermost = ancestry.entries().last().unwrap_or(ancestry.focus());
            // An old ancestry that ended below its top-level window, at a
            // process boundary, holds no entry a walk to the desktop could
            // meet; NVDA's chain went on, and met it at that window.
            let cut = outermost.window.handle != outermost.window.top_level;
            (ancestry.focus().window.top_level, cut)
        });
        let same_top = |old_top: verbatim_model::WindowHandle| old_top == focus.window.top_level;
        match old {
            Some((old_top, true)) if same_top(old_top) => Level::Deeper,
            Some((old_top, false)) if !to_desktop && same_top(old_top) => Level::Deeper,
            Some(_) | None => Level::One,
        }
    }

    /// The commit held now, or the record's start before the first.
    pub(crate) const fn this_commit(&self) -> FocusCommit {
        self.stamp(())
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
    /// served by `run`.
    pub(in crate::machinery) fn detached_on(
        &self,
        run: ProcessRun,
    ) -> Option<AsOf<Self, NodeWindow>> {
        let Now::Detached(ancestry) = &self.now else {
            return None;
        };
        let window = &ancestry.focus.window;
        (window.process.key() == Some(ProcessKey::Run(run))).then(|| self.stamp(window.clone()))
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
                focus: ancestry.focus,
                ancestors: ancestors.map(|(entry, ())| (entry, Kept::Unkept)).collect(),
            },
            reach,
            late: BTreeMap::new(),
        }));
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
                    focus: ancestry.focus,
                    ancestors: ancestors.map(|(entry, _kept)| (entry, ())).collect(),
                }))
            }
            // A focus with no node to drop stays as it is.
            now @ (Now::Starting | Now::Detached(_)) => now,
        };
    }

    /// Whether `identity` is the committed focus's, by NVDA's `==`.
    pub(super) fn is_focus(&self, identity: Option<&Identity>) -> bool {
        let held = self
            .ancestry()
            .and_then(|ancestry| ancestry.focus().identity.as_ref());
        matches!((held, identity), (Some(held), Some(kept)) if held.is(kept))
    }
}
