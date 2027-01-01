//! A focus held, then committed, detached and attached again.

use verbatim_model::Backend;
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_protocol::peer::batch::Known;
use verbatim_protocol::peer::walk_answers::CrossingWalkEnd;
use verbatim_protocol::peer::{
    Cached, Identity, NodeApi, NodeRef, PeerGeneration, ProcessKey, ProcessRun,
};

use super::ancestry::{Ancestry, FoundNow, Reach};
use super::kept_facts::{FocusCommit, FocusHandle, Held, Next, Place, Reattach, SoughtFocus, Walk};
use super::{Focus, FocusView, SEAL};
use crate::control_behaviours::behaviours::Is;
use crate::features::FocusSlot;
use crate::machinery::commands_and_events::event_data::{Entered, Gained};
use crate::machinery::control::Reached;
use crate::machinery::focus::commit::{Commit, Lent, Level};
use crate::machinery::focus::foreground_object::{Foreground, ForegroundView};
use crate::machinery::focus::rule_rounds::RuledControl;
use crate::machinery::focus::{Instance, WhichControl, WhichFocus};
use crate::machinery::jobs::tickets::Ticket;
use crate::machinery::object::Control;
use crate::machinery::tracked_controls::{ControlNumber, HeldRead, ReadControl, TrackedControls};

impl<'a> FocusView<'a> {
    /// What the focus job walks a new focus's ancestry by: the stopping points
    /// of the ancestry held, however it was committed, as
    /// NVDA compares a new focus with whatever ancestors it holds (`api.py`
    /// 98 to 147).
    /// Each entry is given by its runtime id when its identity has one, and
    /// otherwise by the node kept for it, which a walk meets by NVDA's
    /// equality; an entry with neither stops no walk.
    pub(in crate::machinery::focus) fn held(self) -> Walk {
        let known = self.entries().map(known);
        let known = known.enumerate();
        let (places, before) = known
            .filter_map(|(place, known)| Some((place, known?)))
            .unzip();
        Walk {
            before,
            held: self.stamp(Held { places }),
        }
    }

    /// What a walk meets the committed focus by, while that is the one queued as `last`.
    pub(in crate::machinery::focus) fn known_as(self, last: Instance) -> Option<Known> {
        (self.instance() == Some(last)).then(|| known(self.entries().next()?))?
    }

    /// NVDA's focus difference level for the commit of `focus`, whose walk took
    /// `walked` and met the ancestry held at `met`, ending at `end`, as far as
    /// the foreground steps need it:
    /// 1 when the walk met nothing and NVDA's chain would go on to the desktop,
    /// or the top-level window changed.
    fn level(
        self,
        focus: &RuledControl,
        walked: &[(RuledControl, Option<NodeRef>)],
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
        let Some(old) = &self.focus.now else {
            return Level::One;
        };
        // NVDA compares the focus itself with the ancestry held before its
        // ancestors (`api.py` 111 to 142): one held is met at its own level,
        // 1 for the desktop alone. The walk compares only the ancestors.
        // TODO(port): so for a focus with an identity, too.
        let plain = focus.api() == NodeApi::Window && !focus.composed().has(Is::Desktop);
        if plain && self.holds(focus) {
            return Level::Deeper;
        }
        let window = |held| self.controls.read(held).control().window();
        if window(&old.focus).top_level != focus.window().top_level {
            return Level::One;
        }
        // Whether NVDA's two chains, which each go on to the desktop, meet at
        // the top-level window both are in.
        let outermost = window(old.outermost());
        let below = outermost.handle != outermost.top_level;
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

    /// Whether `control` is one of the ancestry held, by NVDA's `==`.
    fn holds(self, control: &Control) -> bool {
        self.entries()
            .any(|held| held.control().is_same_as(control))
    }

    /// The ancestor that the walk which entered the control `below` of the ancestry went
    /// on to, `None` where an older walk had entered it.
    pub(in crate::machinery) fn walked_above(self, below: ControlNumber) -> Option<&'a HeldRead> {
        self.focus.now.as_ref()?.walked_above(below)
    }

    /// Which focus the committed one is, `None` before the first.
    pub(in crate::machinery) fn instance(self) -> Option<Instance> {
        Some(self.focus.now.as_ref()?.instance())
    }

    /// Whether the committed focus is the one queued as `which`, that very focus or
    /// another of the same control: of an MSAA caret event's, the one rule by which
    /// it runs.
    ///
    /// NVDA asks whether the object `is` its focus object, which a queued focus
    /// always becomes at its turn. Here one whose read fails is refused and
    /// the focus before it stays, so that focus, when it is the same control,
    /// answers for it; and any other never does.
    pub(in crate::machinery) fn is_control(self, which: &WhichFocus) -> bool {
        self.queued_as().is_some_and(|focus| focus.is(which))
    }

    /// The committed focus as the focus queued or executed that it is of.
    pub(super) fn queued_as(self) -> Option<WhichFocus> {
        let identity = self.focused()?.identity.clone();
        Some(WhichFocus::object(self.instance()?, identity))
    }

    /// The commit held live, `None` before the first and while detached.
    pub(in crate::machinery) fn live_commit(self) -> Option<FocusCommit> {
        let ancestry = self.focus.now.as_ref()?;
        ancestry.is_live().then(|| self.stamp(()))
    }

    /// The commit held detached, by its focus's window, when that window is
    /// served by `run`, with the API that its focus was read by, whose identity
    /// alone tells whether another read is of the same control.
    pub(in crate::machinery) fn detached_on(
        self,
        run: ProcessRun,
    ) -> Option<(FocusHandle, Backend)> {
        (self.focus.now.as_ref()).filter(|ancestry| !ancestry.is_live())?;
        let focus = self.focused()?;
        let ids = focus.identity.as_ref().and_then(Identity::event_ids);
        let api = ids.map_or(Backend::Uia, |_| Backend::Msaa);
        (focus.window().process.key() == Some(ProcessKey::Run(run)))
            .then(|| (self.stamp(focus.held(Reached::NoNode)), api))
    }

    /// Whether the ancestry has a node that the reader's run `run` gave. Every node of a
    /// live one is of one run of one outpost: a walk never crosses a process, and a run's
    /// end runs in turn before any later run is served.
    pub(in crate::machinery) fn has_node_of(self, run: PeerGeneration) -> bool {
        self.entries()
            .any(|entry| entry.node().is_some_and(|node| node.object().of() == run))
    }

    /// Whether the focus is watched and has no node, a defect: both are written together.
    pub(in crate::machinery::focus) fn lost_its_node(self) -> bool {
        let reach = self.focus.now.as_deref().and_then(Ancestry::reach);
        matches!(reach, Some(Reach::Watched(_))) && self.node().is_none()
    }

    /// Whether `sought` is still the focus held, its node not found.
    pub(in crate::machinery::focus) fn still_sought(self, sought: &SoughtFocus) -> bool {
        let reach = self.ancestry_of(sought).and_then(Ancestry::reach);
        matches!(reach, Some(Reach::Unanswered(_)))
    }

    /// The committed focus, when its node is still to be found and no search
    /// for it is out.
    pub(in crate::machinery::focus) fn to_search(self) -> Option<SoughtFocus> {
        match self.focus.now.as_ref()?.reach()? {
            Reach::Unanswered(None) => self.handle()?.sought(),
            Reach::Unanswered(Some(_)) | Reach::Watched(_) | Reach::Unfound => None,
        }
    }

    /// Whether the element `identity`, told with the values `cached`, is the
    /// committed focus and reads as it did: its role and its name. File
    /// Explorer gives a new item the runtime id of one it destroyed, so the id
    /// alone does not tell (`books/dev/src/reference/uia-bugs.md`, "File Explorer reuses a
    /// destroyed element's runtime ID").
    pub(in crate::machinery) fn reads_as(self, identity: &Identity, cached: &Cached) -> bool {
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
        self,
        last: Instance,
        control: &Control,
    ) -> bool {
        let Some(held) = &self.focus.now else {
            return false;
        };
        held.instance() == last
            && matches!(held.reach(), Some(Reach::Watched(_)))
            && self
                .focused()
                .is_some_and(|focus| focus.reads_the_same(control))
    }

    /// Whether `identity` is the committed focus's, by NVDA's `==`.
    pub(in crate::machinery) fn is_focus(self, identity: Option<&Identity>) -> bool {
        let held = self.focused().and_then(|focus| focus.identity.as_ref());
        Identity::same(held, identity)
    }
}

/// What a walk meets the control `held` by.
fn known(held: &ReadControl) -> Option<Known> {
    let by_id = held.control().identity.as_ref().and_then(Identity::known);
    by_id.or_else(|| Some(Known::Node(held.node()?.into())))
}

impl Focus {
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
    ///
    /// Each control of it enters the table in the order NVDA makes their objects, the
    /// focus first and the outermost last, so that of two of the same event ids the
    /// outermost has them.
    pub(in crate::machinery::focus) fn commit(
        &mut self,
        (controls, foreground): (&mut TrackedControls, &Foreground),
        next: Next,
        commit: Commit<RuledControl>,
        found: FoundNow,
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
        let level = self.view(controls).level(&focus, &walked, met, end);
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
        let (node, reach) = found.apart();
        let reached = match &reach {
            Reach::Watched(_) => node.clone().into(),
            Reach::Unfound => Reached::NoNode,
            Reach::Unanswered(_) => Reached::Unanswered,
        };
        let handle = self.stamp(focus.held(reached));
        let gained = (handle, Gained::new(focus.presented()), focus.behaviours());
        // A focus that was itself in the ancestry held is met first, and NVDA's walk goes
        // no further.
        let was_held = self.view(controls).holds(&focus);
        let is_same = self.view(controls).is_focus(focus.identity.as_ref());
        let held = self.now.take().map(|held| *held);
        let focus = controls.enter(focus, node);
        let walked = walked.into_iter();
        let walked: Vec<_> = walked.map(|(it, node)| controls.enter(it, node)).collect();
        // NVDA's walk made a second object of each of these two, whose place in
        // `liveNVDAObjectTable` an event of the ids finds and says nothing of, since it
        // is no focus ancestor. Of the ancestor held that the walk met (`api.py` 120 to
        // 139), it lives on as the `parent` of the last one walked
        // (`NVDAObjects/__init__.py` 684 to 691).
        let met_again = met.filter(|_| !was_held).zip(held.as_ref());
        let met_again = met_again.and_then(|(met, held)| held.held().nth(met));
        // And of one entered that is the foreground object, at a level where NVDA's walk,
        // whose ancestry always reaches the desktop, met that one, while Core's may have
        // been cut below it. At a level of 1 the object in front is read again.
        let foreground = ForegroundView::of(foreground, controls);
        let is_foreground = |entered: &&HeldRead| {
            let identity = controls.read(entered).control().identity.clone();
            foreground.is(&WhichControl::told(identity))
        };
        let in_front = walked.iter().filter(|_| level == Level::Deeper);
        let in_front = { in_front }.find(is_foreground);
        for entered_twice in met_again.into_iter().chain(in_front) {
            controls.give_up_ids(entered_twice);
        }
        let most = end == CrossingWalkEnd::Most;
        let focus = (focus, instance, reach);
        let now = Ancestry::join(focus, walked, most, (held, is_same), met);
        self.now = Some(Box::new(now));
        Lent {
            gained,
            entered,
            level,
        }
    }

    /// The outermost control of the ancestry held, `None` before the first commit, for
    /// the foreground object to be.
    pub(in crate::machinery) fn outermost(&self) -> Option<HeldRead> {
        Some(self.now.as_ref()?.outermost().shared())
    }

    /// The focus, `None` before the first commit, for the navigator to be.
    pub(in crate::machinery) fn object(&self) -> Option<HeldRead> {
        Some(self.now.as_ref()?.focus.shared())
    }

    /// The control `number`, the focus or an ancestor, for the navigator to be.
    pub(in crate::machinery) fn held(&self, number: ControlNumber) -> Option<HeldRead> {
        let mut held = self.now.as_ref()?.held();
        Some(held.find(|held| held.number() == number)?.shared())
    }

    /// A focus about to be queued or executed.
    pub(in crate::machinery::focus) fn new_instance(&mut self) -> Instance {
        self.instances.next()
    }

    /// Keeps `ticket` in `slot` of the committed focus, if `of` is still
    /// its commit, in the step of the ask; otherwise drops it. Whether it is kept.
    pub(in crate::machinery) fn keep(
        &mut self,
        of: &FocusCommit,
        slot: FocusSlot,
        ticket: Ticket,
    ) -> bool {
        let Some(late) = self.of_mut(of).and_then(Ancestry::late_mut) else {
            return false;
        };
        late.insert(slot, ticket);
        true
    }

    /// The reattach of the commit `detached`, allowed while it is still the
    /// detached one held, the rewrite's own rule. Allowed, it bumps the generation at
    /// once: [`Focus::reattach`] follows in the same step, and the watch made between
    /// reads no focus.
    pub(in crate::machinery::focus) fn next_reattach(
        &mut self,
        controls: &TrackedControls,
        detached: &FocusHandle,
    ) -> Option<Reattach> {
        let ancestry = self.view(controls).ancestry_of(detached)?;
        if ancestry.is_live() {
            return None;
        }
        let focus = controls.read(&ancestry.focus).control().held(());
        self.generation.bump(&SEAL);
        Some(Reattach(self.stamp(focus)))
    }

    /// The detached focus becomes live as `reattach` allowed, reached as
    /// `found`; its ancestors keep no node and it has no late results, as after a
    /// detach.
    pub(in crate::machinery::focus) fn reattach(
        &mut self,
        controls: &mut TrackedControls,
        reattach: Reattach,
        found: FoundNow,
    ) {
        let Reattach(at) = reattach;
        if let Some(ancestry) = self.of_mut(&at) {
            ancestry.reached(controls, found);
        }
    }

    /// `search` is out for the focus's node, or none is any more; the one that was is
    /// dropped. A focus whose node is not sought drops `search`.
    pub(in crate::machinery::focus) fn searched_by(&mut self, search: Option<Ticket>) {
        let reach = (self.now.as_mut()).and_then(|ancestry| ancestry.reach_mut());
        if let Some(Reach::Unanswered(held)) = reach {
            *held = search;
        }
    }

    /// The search for the focus's node ended as `found`, in the step that
    /// [`FocusView::still_sought`] allowed it. It is the same commit, so nothing
    /// held about it goes stale.
    pub(in crate::machinery::focus) fn sought_ends(
        &mut self,
        controls: &mut TrackedControls,
        found: FoundNow,
    ) {
        if let Some(ancestry) = self.now.as_mut().filter(|ancestry| ancestry.is_live()) {
            ancestry.reached(controls, found);
        }
    }

    /// The live focus keeps its ancestry and drops every node, its watch and
    /// its late results. It writes no new focus, so its generation stays.
    pub(in crate::machinery) fn detach(&mut self, controls: &mut TrackedControls) {
        if let Some(ancestry) = &mut self.now {
            ancestry.detach(controls);
        }
    }

    /// Whether the focus `instance`, read as `control`, repeats the committed one
    /// ([`FocusView::is_repeated`]). If so, in this step, that one stands for it, as NVDA
    /// makes the later object its focus, so a third focus is compared with what it kept.
    pub(in crate::machinery::focus) fn repeated(
        &mut self,
        controls: &TrackedControls,
        last: Instance,
        (instance, control): (Instance, &Control),
    ) -> bool {
        let same = self.view(controls).is_repeated(last, control);
        if same && let Some(held) = &mut self.now {
            held.repeated_as(instance);
        }
        same
    }
}
