//! What a commit of the focus writes, and what it lends the events that run
//! after it: NVDA's `api.setFocusObject` (`api.py` 80 to 194).

use std::iter;

use verbatim_model::objects::FollowGroup;
use verbatim_model::{TraceId, UtteranceId};
use verbatim_protocol::peer::step::Found;
use verbatim_protocol::peer::walk_answers::CrossingWalkEnd;
#[cfg(any(test, feature = "sim"))]
use verbatim_protocol::peer::{Identity, NodeApi, NodeWindow};
use verbatim_protocol::peer::{MsaaNodeRef, NodeRef, ProcessRun};
#[cfg(any(test, feature = "sim"))]
use verbatim_protocol::peer::{ProgramOf, PropertyRead, PropertyReads, PropertySet};
use verbatim_rule_types::FocusKind;

use super::finding::{NodeFound, SoughtFocus};
use super::last_queued_focus::Started;
use super::proposal::FromProposal;
use super::record::{FocusView, FoundNow, Held, Next, Reach, Watched};
use super::rule_rounds::{Left, RuledControl, gained};
use super::still_current::AsOf;
use super::{
    AncestorNode, Focus, FocusCommit, FocusHandle, FocusNode, Instance, LastSelection, MenuItem,
};
use crate::control_behaviours::behaviours::Behaviours;
use crate::features::{FocusSlot, FocusedRead};
use crate::machinery::commands_and_events::event_data::{Entered, Gained, Silence};
use crate::machinery::commands_and_events::uia_events::FollowedControl;
use crate::machinery::cx::Cx;
use crate::machinery::jobs::failure::OrEmpty as _;
use crate::machinery::jobs::queue::SharedTurn;
use crate::machinery::jobs::tickets::Ticket;
use crate::machinery::navigator::Review;
use crate::machinery::object::{Control, UnruledControl};
use crate::machinery::reducer::{ByRule, Decision, Defect, NotKept, Shared};
use crate::machinery::requests::Watcher;
#[cfg(any(test, feature = "sim"))]
use crate::machinery::settings_apps_and_rules::rules::Generation;
#[cfg(any(test, feature = "sim"))]
use crate::machinery::settings_apps_and_rules::settings::AppName;
use crate::machinery::tracked_controls::Tracked;

/// What a commit writes, its controls as they were read until the rules have judged them
/// ([`Commit::ruled`]).
pub(super) struct Commit<C = UnruledControl> {
    /// Which focus it commits.
    pub(super) instance: Instance,
    pub(super) focus: NewFocus<C>,
    /// The ancestors walked, nearest first, each with the node by which a later walk
    /// meets an MSAA one, which has no runtime id, by NVDA's equality (`api.py` 98 to
    /// 147): `None` for one that the listener read, which keeps nothing for Core.
    pub(super) walked: Vec<(C, Option<NodeRef>)>,
    /// The place in the held ancestry of the entry the walk met.
    pub(super) met: Option<usize>,
    /// Where the walk ended.
    pub(super) end: CrossingWalkEnd,
    /// The places of the ancestry the walk was given, which the commit refuses
    /// once another commit replaced that ancestry.
    pub(super) held: AsOf<Focus, Held>,
}

/// The focus that a commit writes, with what was found of its node, and the kind of event
/// by which the rules judge it. A reader tells a foreground and a menu start of an MSAA
/// object alone, and [`Self::for_reporter`] hands the kind on to a control of either
/// interface.
pub(in crate::machinery) struct NewFocus<C = UnruledControl> {
    control: C,
    node: NodeFound,
    kind: FocusKind,
}

impl NewFocus {
    /// That of a focus, or of the object with the focus, of any API, at the node that its
    /// read gave.
    pub(super) fn focus(found: Found<FocusedRead, NodeRef>, cx: &Cx) -> Self {
        Self::read_as(FocusKind::Focus, found, cx)
    }

    /// The object of the event `by`, the same way.
    pub(super) fn started(found: Found<FocusedRead, MsaaNodeRef>, by: Started, cx: &Cx) -> Self {
        Self::read_as(by.kind(), found.into(), cx)
    }

    fn read_as(kind: FocusKind, found: Found<FocusedRead, NodeRef>, cx: &Cx) -> Self {
        Self {
            node: NodeFound::Node(found.node.clone()),
            control: UnruledControl::of(found, cx),
            kind,
        }
    }

    /// That of an element that the listener read, `control`, and whose node its own
    /// program was then asked for apart, with what that found.
    pub(super) const fn sought_apart(control: UnruledControl, node: NodeFound) -> Self {
        Self {
            control,
            node,
            kind: FocusKind::Focus,
        }
    }

    /// This control, which gets the focus in the place of `reporter`: by the event of that
    /// one, as NVDA executes it on `focusRedirect` (`eventHandler.py` 331 to 332).
    pub(super) fn for_reporter(self, reporter: &Self) -> Self {
        Self {
            kind: reporter.kind,
            ..self
        }
    }

    /// The kind of the event.
    pub(in crate::machinery) const fn kind(&self) -> FocusKind {
        self.kind
    }
}

impl<C> NewFocus<C> {
    /// The same of what `with` makes of the control.
    pub(in crate::machinery) fn with<D>(self, with: impl FnOnce(C) -> D) -> NewFocus<D> {
        NewFocus {
            control: with(self.control),
            node: self.node,
            kind: self.kind,
        }
    }

    /// The control, and the rest of it, for [`Self::with`] to put it back.
    pub(in crate::machinery) fn apart(self) -> (C, NewFocus<()>) {
        let Self {
            control,
            node,
            kind,
        } = self;
        let rest = NewFocus {
            control: (),
            node,
            kind,
        };
        (control, rest)
    }

    /// The control.
    pub(in crate::machinery) const fn control(&self) -> &C {
        &self.control
    }

    /// Its node, where it was found.
    pub(in crate::machinery) const fn node(&self) -> Option<&NodeRef> {
        match &self.node {
            NodeFound::Node(node) => Some(node),
            NodeFound::Unfound | NodeFound::Unanswered | NodeFound::ReaderEnded => None,
        }
    }

    /// The control alone.
    pub(super) fn into_control(self) -> C {
        self.control
    }
}

impl Commit {
    /// The commit, each control's kind chosen again by its parent's automation id:
    /// the next control's up, and the last's that of the entry the walk met,
    /// `met`. A walk that ended short of a control's parent leaves its parent
    /// unknown. Core's own process is `own`.
    fn under_parents(self, met: Option<&str>, own: ProcessRun) -> Self {
        let above = self
            .walked
            .iter()
            .map(|(control, _)| control.automation_id());
        let above: Vec<_> = above.chain([met]).map(|id| id.map(str::to_owned)).collect();
        let mut above = above.iter().map(Option::as_deref);
        let mut under = |control: UnruledControl| control.under(above.next().flatten(), own);
        Self {
            focus: self.focus.with(&mut under),
            walked: self
                .walked
                .into_iter()
                .map(|(control, node)| (under(control), node))
                .collect(),
            ..self
        }
    }

    /// The commit with what the rules make of the focus and of each ancestor walked, and
    /// the rule that leaves out the focus's own announcement, if one does.
    ///
    /// # Errors
    ///
    /// That the user left the program, which stopped answering.
    pub(super) async fn ruled(
        self,
        cx: &mut Cx,
    ) -> Result<(Commit<RuledControl>, Option<(ByRule, Silence)>), Left> {
        let made = gained(cx, self.focus, self.walked, Option::clone).await?;
        let commit = Commit {
            instance: self.instance,
            focus: made.focus,
            walked: made.above,
            met: self.met,
            end: self.end,
            held: self.held,
        };
        Ok((commit, made.silenced))
    }

    /// The commit, each control that is an MSAA menu item knowing what is above
    /// it: the rest of what the walk took, then `met`, the entry of the ancestry
    /// held that it met and all above that one.
    fn with_menu_items(mut self, met: &[&Control]) -> Self {
        let read: Vec<&Control> = iter::once(&*self.focus.control)
            .chain(self.walked.iter().map(|(control, _)| &**control))
            .chain(met.iter().copied())
            .collect();
        let above = |place: usize| read.iter().skip(place).copied();
        let items = (1..).zip(&read).map(|(up, it)| MenuItem::of(it, above(up)));
        let items: Vec<_> = items.collect();
        let walked = self.walked.iter_mut().map(|(control, _)| control);
        for (control, item) in iter::once(&mut self.focus.control).chain(walked).zip(items) {
            control.is_item(item);
        }
        self
    }
}

impl Commit<RuledControl> {
    /// The outermost entry read, the 99th ancestor, when the walk took the
    /// most ancestors it may. NVDA logs the object one above it, the 100th
    /// ancestor, which it reads and then drops for the desktop (`api.py` 111
    /// to 124); the walk here does not read that one. The entry's name is left
    /// out: a log carries no content.
    fn never_ending(&self) -> Option<Decision> {
        if self.end != CrossingWalkEnd::Most {
            return None;
        }
        let last = self
            .walked
            .last()
            .map_or(&self.focus.control, |(entry, _)| entry);
        Some(Decision::NeverEndingAncestry {
            role: last.read.role().or_empty().copied(),
            window_class: last.class.window_class().map(str::to_owned),
            program: last.window().program.clone(),
        })
    }
}

/// A proof that a focus was committed: [`Shared::commit_focus`] alone makes one.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::machinery) struct Committed(FromProposal);

/// What the commit lends the lists, with each control's behaviours.
pub(super) struct Lent {
    pub(super) gained: (FocusHandle, Gained, Behaviours),
    /// Outermost first.
    pub(super) entered: Vec<(AncestorNode, Entered, Behaviours)>,
    /// NVDA's focus difference level, as the foreground steps judge it.
    pub(super) level: Level,
}

/// NVDA's focus difference level (`api.py` 120 to 139), as far as the
/// foreground steps need it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Level {
    /// 1 or less: the new focus's ancestry shares nothing with the old below
    /// the desktop, so the foreground steps run.
    One,
    /// 2 or more.
    Deeper,
}

impl Shared {
    /// Commits the focus, found as a node or not, with its watch;
    /// detached once committed when the reader asked for its node ended.
    /// `None`, with nothing written, when the ancestry its walk was given is no
    /// longer the one held. The job of `turn` reads for no focus to commit from
    /// then on.
    pub(super) fn commit_focus(
        &mut self,
        turn: &SharedTurn,
        (commit, from): (Commit<RuledControl>, FromProposal),
    ) -> Option<(Committed, Lent, Vec<UtteranceId>)> {
        let trace = turn.borrow().trace();
        if self.core.focus().lost_its_node() {
            self.log_of(trace, Decision::Defect(Defect::FocusLostItsNode));
        }
        let never_ending = commit.never_ending();
        let next = (self.core.holders).change(|all| all.focus.next(&commit));
        let Some(next) = next else {
            self.log_of(trace, Decision::NotFocused(NotKept::Walk));
            return None;
        };
        if let Some(never_ending) = never_ending {
            self.log_of(trace, never_ending);
        }
        let ended = matches!(commit.focus.node, NodeFound::ReaderEnded);
        let reach = match &commit.focus.node {
            NodeFound::Node(node) => {
                let found = next.found(commit.focus.control(), node.clone());
                self.reach(trace, &found, None)
            }
            NodeFound::Unfound | NodeFound::ReaderEnded => Reach::Unfound,
            NodeFound::Unanswered => Reach::Unanswered(None),
        };
        let (lent, expired) = self.core.commit(next, commit, reach);
        if ended {
            (self.core.holders).change(|all| all.focus.detach(&mut all.controls));
        }
        turn.borrow_mut().committed();
        Some((Committed(from), lent, expired))
    }

    /// The focus `focus` that a write commits, watched.
    fn reach(
        &mut self,
        trace: TraceId,
        focus: &FocusNode,
        selection: Option<LastSelection>,
    ) -> FoundNow {
        let node = focus.control().node().clone();
        let watcher = Watcher::Control(FollowedControl::Focus(focus.handle()));
        let watch = self.watch(trace, &node, FollowGroup::Base, watcher);
        let watched = Watched { watch, selection };
        Reach::Watched((node, watched))
    }

    /// The focus of the commit `detached`, held detached, is attached again
    /// at `node`, by which its program reports it focused
    /// ([`compared`](super::with_focus::compared)); nothing changes once another
    /// commit replaced it.
    pub(super) fn reattach(&mut self, trace: TraceId, detached: &FocusHandle, node: NodeRef) {
        let next =
            (self.core.holders).change(|all| all.focus.next_reattach(&all.controls, detached));
        let Some(next) = next else {
            return;
        };
        let reach = self.reach(trace, &next.found(node), Some(LastSelection::STARTED));
        (self.core.holders).change(|all| all.focus.reattach(&mut all.controls, next, reach));
    }

    /// The search for the node of the focus `sought` ended with `node`, or
    /// with the answer that it has none: its node, watched, when it was found
    /// and the focus is still that one. It writes no new focus.
    pub(super) fn found(
        &mut self,
        trace: TraceId,
        sought: &SoughtFocus,
        node: Option<NodeRef>,
    ) -> Option<FocusNode> {
        if !self.core.focus().still_sought(sought) {
            return None;
        }
        let Some(node) = node else {
            self.sought_ends(Reach::Unfound);
            return None;
        };
        let found = sought.found(node);
        let reach = self.reach(trace, &found, Some(LastSelection::STARTED));
        self.sought_ends(reach);
        Some(found)
    }

    /// The search for the focus's node ended as `found`.
    fn sought_ends(&mut self, found: FoundNow) {
        (self.core.holders).change(|all| all.focus.sought_ends(&mut all.controls, found));
    }

    /// Keeps a late result about the focus `of` in `slot`, or drops it.
    pub(in crate::machinery) fn keep_for(
        &mut self,
        trace: TraceId,
        of: &FocusCommit,
        slot: FocusSlot,
        ticket: Ticket,
    ) {
        let kept = (self.core.holders).change(|all| all.focus.keep(of, slot, ticket));
        if !kept {
            self.log_of(trace, Decision::NotFocused(NotKept::Late(slot)));
        }
    }

    /// Writes the review position of the focus `of`, or drops it: a range
    /// for an older commit is logged, and a follow's `Unset` is not, as
    /// NVDA's `handleCaretMove` returns for an object no longer the
    /// navigator (`review.py` 165 to 176).
    pub(super) fn review_to(&mut self, trace: TraceId, of: &FocusNode, review: Review) {
        match (self.core.holders).change(|all| all.review_to(of, review)) {
            Ok(()) | Err(Review::Unset) => {}
            Err(Review::Text { .. }) => {
                self.log_of(trace, Decision::NotFocused(NotKept::Review));
            }
        }
    }
}

impl crate::Core {
    /// The commit's transition, the write `next` allowed: the focus's
    /// record, then the settings' hold, which judges the ancestry before and
    /// after, then the navigator, which follows by the settings then in force, as
    /// NVDA switches profiles first (`api.py` 183 to 190), then the judge of the
    /// focus speech not yet ended. The utterances it finds expired.
    fn commit(
        &mut self,
        next: Next,
        commit: Commit<RuledControl>,
        found: FoundNow,
    ) -> (Lent, Vec<UtteranceId>) {
        let before = (self.focus().focused()).map(|_| self.stacked_by());
        let lent = self.holders.change(|all| all.commit(next, commit, found));
        if let Some(focus) = self.holders.focus().app_names().next() {
            self.settings.committed(before, focus);
        }
        self.navigator_follows();
        let foreground = self.holders.foreground();
        let expired = self.focus().expired(&self.utterances, foreground);
        (lent, expired)
    }

    /// Whether the focus `control` repeats the committed one ([`Focus::repeated`]), which
    /// then stands for it: a navigator that follows the focus goes back to that one, as
    /// NVDA makes the later object its focus (`api.py` 189 to 190).
    pub(super) fn repeated(&mut self, last: Instance, control: (Instance, &Control)) -> bool {
        let same = (self.holders).change(|all| all.focus.repeated(&all.controls, last, control));
        if same {
            self.navigator_follows();
        }
        same
    }

    /// The focus's record, with what the table has of its controls.
    #[must_use]
    pub const fn focus(&self) -> FocusView<'_> {
        self.holders.focus()
    }

    /// The number of a focus about to be queued or executed.
    pub(in crate::machinery) fn new_instance(&mut self) -> Instance {
        self.holders.change(|all| all.focus.new_instance())
    }

    /// Commits a focus no reader read, for a test or a replay: an ancestry of
    /// one entry in `window`, with no identity and nothing read, found as the
    /// node with its watch's ticket or not found. The last queued focus is
    /// left as it was.
    ///
    /// # Panics
    ///
    /// Never: every property is answered.
    #[cfg(any(test, feature = "sim"))]
    #[expect(clippy::expect_used, reason = "every property is answered")]
    pub fn commit_focus_fixture(&mut self, reach: Option<(NodeRef, Ticket)>, window: NodeWindow) {
        let commit = self.fixture(((NodeApi::Uia, window), Vec::new()));
        let reach = match reach {
            Some((node, watch)) => {
                let watched = Watched {
                    watch,
                    selection: None,
                };
                Reach::Watched((node, watched))
            }
            None => Reach::Unfound,
        };
        let next = self.holders.change(|all| all.focus.next(&commit));
        let next = next.expect("the ancestry it was given is the one held, in this step");
        // A fixture's commit drops no stale speech: no job's speech awaits it.
        let _expired = self.commit(next, commit, reach);
    }

    /// Commits, for a test, a focus no reader read and its ancestors, nearest
    /// first, each read through the API and in the window given, with no
    /// identity and nothing read; the focus is not found.
    ///
    /// # Panics
    ///
    /// Never: every property is answered.
    #[cfg(any(test, feature = "sim"))]
    #[expect(clippy::expect_used, reason = "every property is answered")]
    pub fn commit_ancestry_fixture(
        &mut self,
        focus: (NodeApi, NodeWindow),
        ancestors: Vec<(NodeApi, NodeWindow)>,
    ) {
        let commit = self.fixture((focus, ancestors));
        let next = self.holders.change(|all| all.focus.next(&commit));
        let next = next.expect("the ancestry it was given is the one held, in this step");
        // A fixture's commit drops no stale speech: no job's speech awaits it.
        let _expired = self.commit(next, commit, Reach::Unfound);
    }

    /// [`fixture_commit`] of the focus and its ancestors `of`.
    #[cfg(any(test, feature = "sim"))]
    fn fixture(&mut self, of: FixtureAncestry) -> Commit<RuledControl> {
        let (own, rules) = (self.own, self.rules.newest());
        (self.holders).change(|all| fixture_commit((all, own, rules), of.0, of.1))
    }
}

/// A fixture's focus and its ancestors, nearest first, each with its API and window.
#[cfg(any(test, feature = "sim"))]
type FixtureAncestry = ((NodeApi, NodeWindow), Vec<(NodeApi, NodeWindow)>);

impl Tracked {
    /// The write of `commit` that `next` allowed, its focus reached as `found`.
    pub(super) fn commit(
        &mut self,
        next: Next,
        commit: Commit<RuledControl>,
        found: FoundNow,
    ) -> Lent {
        let beside = (&mut self.controls, &self.foreground);
        self.focus.commit(beside, next, commit, found)
    }
}

/// A commit no reader read, in Core's process `own`, of the ancestry `focus`
/// holds now: the focus `focused` and its ancestors `ancestors`, nearest first,
/// each of its API in its window, with nothing read and no identity but a plain
/// window's.
#[cfg(any(test, feature = "sim"))]
pub(super) fn fixture_commit(
    (all, own, rules): (&mut Tracked, ProcessRun, &Generation),
    focused: (NodeApi, NodeWindow),
    ancestors: Vec<(NodeApi, NodeWindow)>,
) -> Commit<RuledControl> {
    let entry = |of| fixture_control(of, own, rules);
    let walked = ancestors.into_iter().map(|each| (entry(each), None));
    Commit {
        instance: all.focus.new_instance(),
        walked: walked.collect(),
        focus: NewFocus {
            control: entry(focused),
            node: NodeFound::Unfound,
            kind: FocusKind::Focus,
        },
        met: None,
        end: CrossingWalkEnd::Exhausted,
        held: all.focus().held().held,
    }
}

/// One control of it.
#[cfg(any(test, feature = "sim"))]
#[expect(clippy::expect_used, reason = "every property is answered")]
pub(in crate::machinery) fn fixture_control(
    (api, mut window): (NodeApi, NodeWindow),
    own: ProcessRun,
    rules: &Generation,
) -> RuledControl {
    // No listener told this window's program: it names none.
    if let ProgramOf::Owner(program) = &mut window.program {
        program.name = AppName::NotRead;
    }
    let nothing = FocusedRead::PROPERTIES.iter().map(|id| PropertyRead {
        id: *id,
        value: Ok(None),
    });
    let read = FocusedRead::parse(PropertyReads(nothing.collect()));
    let found = Found {
        node: api,
        identity: (api == NodeApi::Window).then(|| Identity::window(window.handle)),
        window,
        read: read.expect("every property answered"),
    };
    RuledControl::fixture(UnruledControl::made(found, own, rules))
}

/// `commit`, each control's kind chosen by its parent, and what is above each menu
/// item kept with it.
pub(super) fn corrected(cx: &Cx, commit: Commit) -> Commit {
    cx.with(false, |shared| {
        let met = shared.core.focus().entries_met(&commit.held, commit.met);
        let met: Vec<_> = met.map(|entry| &**entry.control()).collect();
        let parent = met.first().and_then(|entry| entry.automation_id());
        let own = shared.core.own;
        commit.under_parents(parent, own).with_menu_items(&met)
    })
}
