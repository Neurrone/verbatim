//! The focus: the job a UI Automation or MSAA focus becomes, which judges,
//! reads, commits and then runs the `FocusEntered` and `GainFocus` lists, as
//! NVDA's `executeEvent` and `api.setFocusObject` do (`eventHandler.py` 312
//! to 429, `api.py` 80 to 194), the commit's steps, and the reattach job.
//! The focus's record and its kept facts are its record module's, which
//! holds no job. Features never read, find, watch or keep a focus; their
//! handlers are lent it as an [`On::Focus`], judge a kept one only through
//! `Cx::is` and `Cx::still`, and keep a late result about it only through
//! `UnkeptFocus::keep_for`.

mod candidate;
mod cells;
mod finding;
mod foreground;
mod instance;
mod reading;
mod record;
mod subject;
mod text;
mod with_focus;

pub(in crate::machinery) use with_focus::queue_object_with_focus;

use std::convert::Infallible;
use std::iter;
use std::sync::Arc;

use verbatim_model::objects::FollowGroup;
use verbatim_model::{Backend, Phrase, TraceId, UtteranceId};
use verbatim_protocol::peer::UiaFocusTell;
use verbatim_protocol::peer::batch::Redirect;
use verbatim_protocol::peer::plan::{completion, focus_of, of_msaa_event};
use verbatim_protocol::peer::walk::Steps;
use verbatim_protocol::peer::walk_answers::CrossingWalkEnd;
use verbatim_protocol::peer::{CoreRef, EventKind, ProcessKey, ProcessRun, Token};
use verbatim_protocol::peer::{Identity, MsaaNodeRef, NodeRef, NotRead, Unanswered};
#[cfg(any(test, feature = "sim"))]
use verbatim_protocol::peer::{NodeApi, NodeWindow, step::Found};
#[cfg(any(test, feature = "sim"))]
use verbatim_protocol::peer::{ProgramOf, PropertyRead, PropertyReads, PropertySet};

#[cfg(test)]
pub(crate) use record::EntryFields;

use super::rules::Generation;
pub use record::{AncestorNode, Focus, FocusCommit, FocusHandle, FocusNode, Review};
pub(crate) use record::{AncestryEntry, LastSelection, Place};
use record::{Held, Kept, MOST_ANCESTORS, Next, Reach, Watched};

use super::as_of::AsOf;
use super::commands::{self, SayAllAtPress};
use super::control::{ControlRef, KeptNode, NodePlan};
use super::cx::Cx;
use super::event::{Event, EventElement};
use super::events::{self, Ended, Refocused, Start};
use super::failure::{GaveUp, OrEmpty as _};
use super::links::Watcher;
use super::object::{self, Control, Described};
use super::queue::last_focus::Swapped;
use super::queue::{Entry, Running};
use super::reducer::{Decision, NotKept, Shared};
#[cfg(any(test, feature = "sim"))]
use super::settings::AppName;
use super::started::{About, place_of_node};
use super::thing::{KeptElement, Thing};
use super::tickets::{Awaited, Ticket};
use super::what::{Carried, Entered, Gained, On};
use crate::core::Core;
use crate::features::announcement::Presented;
use crate::features::{self, EnteredRead, FocusSlot, FocusedRead};
use crate::objects::behaviours::{Behaviours, Judged};
use verbatim_control_protocol::JobPlace;

pub(super) use candidate::Candidate;
use candidate::gain_drawn;
pub(in crate::machinery) use candidate::{
    Tests, Unforced, candidate, parents_of, unforced, window_api,
};
use cells::Cells;
pub use finding::CaretFocus;
use finding::NodeFound;
use foreground::foreground_steps;
pub(in crate::machinery) use instance::Instance;
pub(crate) use instance::WhichControl;
use reading::{ToCommit, read_and_commit, read_no_ancestry};
pub(in crate::machinery) use subject::MenuItem;
pub(crate) use subject::Subject;
pub(crate) use text::FocusText;

/// What a commit writes, besides its node.
struct Commit {
    /// Which focus it commits.
    instance: Instance,
    focus: Control,
    /// The ancestors walked, nearest first, each with its node.
    walked: Vec<(Control, Kept)>,
    /// The place in the held ancestry of the entry the walk met.
    met: Option<usize>,
    /// Where the walk ended.
    end: CrossingWalkEnd,
    /// The places of the ancestry the walk was given, which the commit refuses
    /// once another commit replaced that ancestry.
    held: AsOf<Focus, Held>,
}

impl Commit {
    /// The commit, each control's kind chosen again by its parent's automation id:
    /// the next control's up, and the last's that of the entry the walk met,
    /// `met`. A walk that ended short of a control's parent leaves its parent
    /// unknown.
    fn under_parents(self, met: Option<&str>) -> Self {
        let above = self
            .walked
            .iter()
            .map(|(control, _)| control.automation_id());
        let above: Vec<_> = above.chain([met]).map(|id| id.map(str::to_owned)).collect();
        let mut above = above.iter().map(Option::as_deref);
        let mut under = |control: Control| control.under(above.next().flatten());
        Self {
            focus: under(self.focus),
            walked: self
                .walked
                .into_iter()
                .map(|(control, kept)| (under(control), kept))
                .collect(),
            ..self
        }
    }

    /// The commit, each control that is an MSAA menu item knowing what is above
    /// it: the rest of what the walk took, then `met`, the entry of the ancestry
    /// held that it met and all above that one.
    fn with_menu_items(mut self, met: &[&Control]) -> Self {
        let read: Vec<_> = iter::once(&self.focus)
            .chain(self.walked.iter().map(|(control, _)| control))
            .chain(met.iter().copied())
            .collect();
        let above = |place: usize| read.iter().skip(place).copied();
        let items = (1..).zip(&read).map(|(up, it)| MenuItem::of(it, above(up)));
        let items: Vec<_> = items.collect();
        let walked = self.walked.iter_mut().map(|(control, _)| control);
        for (control, item) in iter::once(&mut self.focus).chain(walked).zip(items) {
            control.lasting.menu_item = item;
        }
        self
    }

    /// The outermost entry read, the 99th ancestor, when the walk took the
    /// most ancestors it may. NVDA logs the object one above it, the 100th
    /// ancestor, which it reads and then drops for the desktop (`api.py` 111
    /// to 124); the walk here does not read that one. The entry's name is left
    /// out: a log carries no content.
    fn never_ending(&self) -> Option<Decision> {
        if self.end != CrossingWalkEnd::Most {
            return None;
        }
        let last = self.walked.last().map_or(&self.focus, |(entry, _)| entry);
        Some(Decision::NeverEndingAncestry {
            role: last.read.role().or_empty().copied(),
            window_class: last.class.window_class().map(str::to_owned),
            program: last.window().program.clone(),
        })
    }
}

/// What the commit lends the lists, with each control's behaviours.
struct Lent {
    gained: (FocusHandle, Gained, Behaviours),
    /// Outermost first.
    entered: Vec<(AncestorNode, Entered, Behaviours)>,
    /// NVDA's focus difference level, as the foreground steps judge it.
    level: Level,
    /// The ancestry's outermost entry, NVDA's `ancestors[1]` with the focus
    /// its last fallback: the foreground object when the window in front
    /// cannot be read.
    outermost: ControlRef<()>,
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
    /// Commits the focus, `found` as a node or not, with its watch and no
    /// review position;
    /// detached once committed when the reader asked for its node ended.
    /// `None`, with nothing written, when the ancestry its walk was given is no
    /// longer the one held.
    fn commit_focus(
        &mut self,
        trace: TraceId,
        found: NodeFound,
        commit: Commit,
    ) -> Option<(Lent, Vec<UtteranceId>)> {
        let never_ending = commit.never_ending();
        let Some(next) = self.core.focus.next(&commit) else {
            self.log_of(trace, Decision::NotFocused(NotKept::Walk));
            return None;
        };
        if let Some(never_ending) = never_ending {
            self.log_of(trace, never_ending);
        }
        let ended = matches!(found, NodeFound::ReaderEnded);
        let reach = match found {
            NodeFound::Node(node) => self.reach(trace, &next.found(&commit.focus, node), None),
            NodeFound::Unfound | NodeFound::ReaderEnded => Reach::Unfound,
            NodeFound::Unanswered => Reach::Unanswered(None),
        };
        let committed = self.core.commit(next, commit, reach);
        if ended {
            self.core.focus.detach();
        }
        Some(committed)
    }

    /// The focus `focus` that a write commits, watched.
    fn reach(
        &mut self,
        trace: TraceId,
        focus: &FocusNode,
        selection: Option<LastSelection>,
    ) -> Reach {
        let node = focus.control().node().clone();
        let watcher = Watcher::Focus(focus.handle());
        let watch = self.watch(trace, &node, FollowGroup::Base, watcher);
        Reach::Watched(Watched {
            node,
            watch,
            review: Review::Unset,
            selection,
        })
    }

    /// The focus of the commit `detached`, held detached, is attached again
    /// at `node` when its program reports it, `identity`, focused; otherwise
    /// nothing changes.
    fn reattach(
        &mut self,
        trace: TraceId,
        detached: &FocusHandle,
        identity: Option<&Identity>,
        node: NodeRef,
    ) {
        let Some(next) = self.core.focus.next_reattach(detached, identity) else {
            return;
        };
        let reach = self.reach(trace, &next.found(node), Some(LastSelection::STARTED));
        self.core.focus.reattach(next, reach);
    }

    /// The search for the node of the focus `sought` ended with `node`, or
    /// with the answer that it has none: its node, watched, when it was found
    /// and the focus is still that one. It writes no new focus.
    fn found(
        &mut self,
        trace: TraceId,
        sought: &finding::SoughtFocus,
        node: Option<NodeRef>,
    ) -> Option<FocusNode> {
        if !self.core.focus.still_sought(sought) {
            return None;
        }
        let Some(node) = node else {
            self.core.focus.sought_ends(Reach::Unfound);
            return None;
        };
        let found = sought.found(node);
        let reach = self.reach(trace, &found, Some(LastSelection::STARTED));
        self.core.focus.sought_ends(reach);
        Some(found)
    }

    /// Keeps a late result about the focus `of` in `slot`, or drops it.
    pub(in crate::machinery) fn keep_for(
        &mut self,
        trace: TraceId,
        of: &FocusCommit,
        slot: FocusSlot,
        ticket: Ticket,
    ) {
        if let Err(ticket) = self.core.focus.keep(of, slot, ticket) {
            drop(ticket);
            self.log_of(trace, Decision::NotFocused(NotKept::Late(slot)));
        }
    }

    /// Writes the review position of the focus `of`, or drops it: a range
    /// for an older commit is logged, and a follow's `Unset` is not, as
    /// NVDA's `handleCaretMove` returns for an object no longer the
    /// navigator (`review.py` 165 to 176).
    fn review_to(&mut self, trace: TraceId, of: &FocusNode, review: Review) {
        match self.core.focus.review_to(of, review) {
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
    /// after, then the judge of the focus speech not yet ended. The
    /// utterances it finds expired.
    fn commit(&mut self, next: Next, commit: Commit, reach: Reach) -> (Lent, Vec<UtteranceId>) {
        let before = (self.focus.focused()).map(|_| self.focus.app_names().cloned().collect());
        let lent = self.focus.commit(next, commit, reach);
        let say_all = matches!(commands::say_all_reads(self), SayAllAtPress::Running(_));
        if let Some(focus) = self.focus.app_names().next() {
            self.settings.committed(before, focus, say_all);
        }
        let expired = self.focus.expired(&self.utterances, &self.foreground);
        (lent, expired)
    }

    /// The focus's record.
    #[must_use]
    pub const fn focus(&self) -> &Focus {
        &self.focus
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
        let commit = fixture_commit(
            (&mut self.focus, self.own, self.rules.newest()),
            (NodeApi::Uia, window),
            Vec::new(),
        );
        let reach = match reach {
            Some((node, watch)) => Reach::Watched(Watched {
                node,
                watch,
                review: Review::Unset,
                selection: None,
            }),
            None => Reach::Unfound,
        };
        let next = self.focus.next(&commit);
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
        let commit = fixture_commit(
            (&mut self.focus, self.own, self.rules.newest()),
            focus,
            ancestors,
        );
        let next = self.focus.next(&commit);
        let next = next.expect("the ancestry it was given is the one held, in this step");
        // A fixture's commit drops no stale speech: no job's speech awaits it.
        let _expired = self.commit(next, commit, Reach::Unfound);
    }
}

/// A commit no reader read, in Core's process `own`, of the ancestry `focus`
/// holds now: the focus `focused` and its ancestors `ancestors`, nearest first,
/// each of its API in its window, with nothing read and no identity but a plain
/// window's.
#[cfg(any(test, feature = "sim"))]
#[expect(clippy::expect_used, reason = "every property is answered")]
fn fixture_commit(
    (focus, own, rules): (&mut Focus, ProcessRun, &Generation),
    focused: (NodeApi, NodeWindow),
    ancestors: Vec<(NodeApi, NodeWindow)>,
) -> Commit {
    let entry = |(api, mut window): (NodeApi, NodeWindow)| {
        // No listener told this window's program: it names none.
        if let ProgramOf::Owner(program) = &mut window.program {
            program.name = AppName::NotRead;
        }
        let nothing = FocusedRead::PROPERTIES.iter().map(|id| PropertyRead {
            id: *id,
            value: Ok(None),
        });
        let read = FocusedRead::parse(PropertyReads(nothing.collect()));
        let read = read.expect("every property answered");
        let found = Found {
            node: api,
            identity: (api == NodeApi::Window).then(|| Identity::window(window.handle)),
            window,
            read,
        };
        Control::made(found, own, rules)
    };
    let walked = ancestors
        .into_iter()
        .map(|each| (entry(each), Kept::Unkept));
    Commit {
        instance: focus.new_instance(),
        walked: walked.collect(),
        focus: entry(focused),
        met: None,
        end: CrossingWalkEnd::Exhausted,
        held: focus.held().held,
    }
}

/// The focus jobs: what a UI Automation focus becomes, what the drain
/// chose of the MSAA focuses and foregrounds, and a detached focus attached
/// again at its program's new outpost.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct Job(Kind);

#[derive(Debug, serde::Serialize, serde::Deserialize)]
enum Kind {
    Gain(Instance, Box<Event<EventElement>>),
    /// An MSAA object, or the object with the focus, that a path queued as NVDA
    /// queues `gainFocus` on an object it built: its node, read with its
    /// ancestors at the job's turn.
    /// With the kind of the event it was chosen from, `None` for the object
    /// with the focus, and the focus it may repeat, `None` when it repeats none.
    Drawn(
        Instance,
        #[serde(with = "crate::machinery::saved::held")] NodeRef,
        Option<EventKind>,
        Option<Instance>,
    ),
    /// The content of a window inside, of an MSAA focus event on the control in whose
    /// place a rule put it, with what it keeps of that one: read and queued as `Drawn`.
    InPlace(
        Instance,
        #[serde(with = "crate::machinery::saved::held")] MsaaNodeRef,
        Swapped,
        Option<Instance>,
    ),
    /// What the search made again for the node of a focus whose program stopped
    /// answering found.
    Searched(finding::Searched),
    Reattach(ProcessRun),
    Initial,
    Fake,
    Retake(RetakenAfter),
}

/// What the focus is read again after ([`Job::retake`]).
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery) enum RetakenAfter {
    /// A listener that replaced another is registered, and an event may have
    /// been missed meanwhile.
    NewListener,
    /// The listener changed the rules it uses, so a pair of events may have
    /// been refused, half by each side's rules. No event was missed. This is
    /// said of a reload that has ended, after the focus found, which would cut
    /// it off.
    Reload(Vec<Phrase>),
}

impl KeptElement for EventElement {
    fn kept_element(&self) -> Option<&EventElement> {
        Some(self)
    }
}

impl Job {
    /// The focus job of `tell`, a UI Automation focus on the element of
    /// `token` that the listener judged by `rules`, queued as `instance`.
    pub(in crate::machinery) fn of_focus(
        instance: Instance,
        (tell, rules): (UiaFocusTell, Arc<Generation>),
        token: CoreRef<Token>,
    ) -> Self {
        let element = EventElement::new(token, Some(tell.element.identity()));
        Self(Kind::Gain(
            instance,
            Box::new(Event::of_focus(tell, element, rules)),
        ))
    }

    /// Attaches a focus detached on `run` again, once `run`'s new outpost is
    /// up.
    pub(in crate::machinery) const fn reattach(run: ProcessRun) -> Self {
        Self(Kind::Reattach(run))
    }

    /// The focus job of the object of `node`, NVDA's object queued with
    /// `gainFocus` (`IAccessibleHandler/__init__.py` 782): read with its
    /// ancestors at its turn, as `doPreGainFocus` reads them
    /// (`eventHandler.py` 386). `event` is the kind of the event it was
    /// chosen from, if one named it, `instance` what it is queued as, and
    /// `may_repeat` the focus it says nothing after if it reads the same.
    pub(in crate::machinery) const fn drawn(
        instance: Instance,
        node: NodeRef,
        event: Option<EventKind>,
        may_repeat: Option<Instance>,
    ) -> Self {
        Self(Kind::Drawn(instance, node, event, may_repeat))
    }

    /// The same of the content `node` in the place of the control of `swapped`.
    pub(in crate::machinery) const fn in_place(
        instance: Instance,
        node: MsaaNodeRef,
        swapped: Swapped,
        may_repeat: Option<Instance>,
    ) -> Self {
        Self(Kind::InPlace(instance, node, swapped, may_repeat))
    }

    /// NVDA's `_setInitialFocus` (`core.py` 422 to 435), which the reducer
    /// queues once as it starts, and which queues itself again behind a focus
    /// that waits.
    pub(in crate::machinery) const fn initial() -> Self {
        Self(Kind::Initial)
    }

    /// NVDA's `_fakeFocus` (`IAccessibleHandler/__init__.py` 990 to 1002),
    /// which a menu or switch end with no valid focus queues 50 ms later.
    pub(in crate::machinery) const fn fake() -> Self {
        Self(Kind::Fake)
    }

    /// The focus read again, which the reducer queues once a listener that
    /// replaced another is registered (ADR 0003, "Limits accepted"), and once
    /// the listener's use of rules changed.
    pub(in crate::machinery) const fn retake(after: RetakenAfter) -> Self {
        Self(Kind::Retake(after))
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
            Kind::Gain(..) | Kind::Drawn(..) | Kind::InPlace(..) => "focus",
            Kind::Searched(_) => "focus search",
            Kind::Reattach(_) => "reattach",
            Kind::Initial => "initial focus",
            Kind::Fake => "fake focus",
            Kind::Retake(_) => "focus retake",
        }
    }

    fn about(&self) -> About {
        match &self.0 {
            Kind::Gain(_, event) => About::event(event),
            Kind::Drawn(_, node, event, _) => About {
                event: *event,
                place: place_of_node(node),
            },
            Kind::InPlace(_, node, _, _) => About {
                event: Some(EventKind::MsaaFocus),
                place: place_of_node(&node.clone().into()),
            },
            Kind::Reattach(run) => About::place(JobPlace::Program(ProcessKey::Run(*run))),
            Kind::Searched(searched) => About::place(searched.place()),
            // Each finds the focus at its turn.
            Kind::Initial | Kind::Fake | Kind::Retake(_) => About::NOTHING,
        }
    }

    fn run(self, mut cx: Cx) -> Running {
        match self.0 {
            Kind::Gain(instance, event) => Box::pin(async move {
                let gained = gain_element(&mut cx, instance, *event).await;
                or_gave_up(&mut cx, instance, gained)
            }),
            Kind::Drawn(instance, node, _, may_repeat) => Box::pin(async move {
                let gained = gain_drawn(&mut cx, (instance, node), may_repeat).await;
                or_gave_up(&mut cx, instance, gained)
            }),
            Kind::InPlace(instance, node, swapped, may_repeat) => Box::pin(async move {
                let focus = ToCommit::InPlace(node, swapped);
                let gained = read_and_commit(&mut cx, (instance, focus), may_repeat).await;
                or_gave_up(&mut cx, instance, gained)
            }),
            Kind::Searched(searched) => Box::pin(searched.run(cx)),
            Kind::Reattach(run) => Box::pin(reattach(cx, run)),
            Kind::Initial => Box::pin(with_focus::initial(cx)),
            Kind::Fake => Box::pin(with_focus::fake(cx)),
            Kind::Retake(after) => Box::pin(with_focus::retake(cx, after)),
        }
    }
}

/// `gained`, how the job of the focus queued as `instance` ended. One that gave
/// up leaves the focus told again to be read, and is no repeat.
fn or_gave_up(cx: &mut Cx, instance: Instance, gained: Result<(), GaveUp>) -> Result<(), GaveUp> {
    if gained.is_err() {
        cx.with(false, |shared| {
            shared.core.queue.last_focus.gave_up(instance);
        });
    }
    gained
}

/// A focus detached on `run` becomes live again, silently, when `run`'s new
/// outpost reports the same element focused: only its node is found again,
/// under a new commit's number, so that nothing held across a wait writes
/// into it. The element is asked for by the API that the focus was read by, since
/// UI Automation's identity of an MSAA focus's window is not the object's.
/// Nothing is spoken, announced or told to the profiles.
async fn reattach(mut cx: Cx, run: ProcessRun) -> Result<(), GaveUp> {
    let detached = cx.read_for(|core, run| core.focus.detached_on(*run), run);
    let Some((detached, api)) = detached else {
        return Ok(());
    };
    let window = detached.control().window();
    let asked = match api {
        Backend::Uia => focus_of::<()>(),
        Backend::Msaa => {
            of_msaa_event::<()>(with_focus::client(window.handle), Redirect::FocusChain)
        }
    };
    let found = cx.ask_prepared(Thing::from(window), asked).await;
    let Ok(found) = found else {
        return Ok(());
    };
    cx.with_turn(true, |shared, turn| {
        let trace = turn.borrow().trace();
        shared.reattach(trace, &detached, found.identity.as_ref(), found.node);
    });
    Ok(())
}

/// A UI Automation focus, judged as it joined.
async fn gain_element(
    cx: &mut Cx,
    instance: Instance,
    event: Event<EventElement>,
) -> Result<(), GaveUp> {
    let element = event.object();
    // Whether this commit tried ran the committed focus's waiting watch
    // items: once per commit tried, as in `reading::read_and_commit`.
    let mut pumped = false;
    loop {
        let held = cx.read(|core| core.focus.held());
        // The read, its walk stopping at the ancestry held or at an MSAA
        // window.
        let heard =
            cx.read_focus_event::<FocusedRead, EnteredRead>(element, held.stop(MOST_ANCESTORS));
        let heard = heard.await?;
        if let Some(why) = heard.element.read.unmade() {
            return Err(why.into());
        }
        let ancestry = match heard.ancestors {
            Ok(ancestry) => ancestry,
            Err(failed) => match read_no_ancestry(failed)? {
                Some(ancestry) => ancestry,
                None => return Ok(()),
            },
        };
        let mut walked: Vec<_> = ancestry
            .nodes
            .into_iter()
            .map(|found| (Control::of(found, cx), Kept::Unkept))
            .collect();
        let mut end = ancestry.end;
        // The program's focus, with the walk on through MSAA when the
        // listener's ended at an MSAA window (ADR 0003, "A UI Automation
        // focus read"); a completion that fails, or that the program stops
        // answering, leaves the listener's part, which meets nothing.
        let mut found = None;
        if let CrossingWalkEnd::Msaa(window) = end
            && let Some(left) = left_of(MOST_ANCESTORS, walked.len())
        {
            end = CrossingWalkEnd::Exhausted;
            let asked = completion::<(), EnteredRead>(window, held.stop(left));
            match cx.ask_prepared(Thing::from(&event), asked).await {
                Ok(completed) => {
                    if let Ok(ancestry) = completed.ancestors {
                        let ancestors = ancestry.nodes.into_iter();
                        walked.extend(ancestors.map(|found| {
                            let node = Kept::Node(found.node.clone());
                            (Control::of(found, cx), node)
                        }));
                        end = ancestry.end;
                    }
                    let focus = completed
                        .focus
                        .map(|found| (found.identity, found.node, found.read));
                    found = Some(focus.map_err(NotRead::Step));
                }
                Err(why @ Unanswered::Left) => return Err(why.into()),
                Err(why @ Unanswered::NotResponding) => {
                    found = Some(Err(NotRead::Unanswered(why)));
                }
                // The walk's part is kept, which meets nothing past the window.
                Err(Unanswered::NotThere | Unanswered::ReaderEnded | Unanswered::Malformed) => {}
            }
        }
        let met = held.held.met(end)?;
        // The narrow ordering rule (ADR 0003): a focus inside the committed
        // one comes after that focus's waiting changes, which another process
        // told.
        if !pumped
            && met == Some(0)
            && let Some(mark) = cx.read(pumped_watch)
        {
            pumped = true;
            cx.run_watch_pending(mark.pump()).await;
            if !cx.still(&mark) {
                continue;
            }
        }
        // The node: the program's focus, when it is the element read, or else
        // the event's own window's element, when it is: by now the
        // program's focus may have moved on for a moment, as Notepad's does
        // while its window comes to the front.
        // TODO(port): find an element inside a larger window by its path (ADR
        // 0001, "The outpost's own element"); until then its focus has no node
        // when its program reports another element as focused.
        let own_identity = heard.element.identity.as_ref();
        let mut node = match found {
            Some(found) => NodeFound::of(own_identity, found)?,
            None => finding::by_focus(cx, Thing::from(&event), own_identity).await?,
        };
        // With no identity, no element could be shown to be the event's.
        if matches!(node, NodeFound::Unfound)
            && let Some(own_identity) = own_identity
        {
            let window = heard.element.window.handle;
            let above = walked.first().map(|(control, _)| control.window().handle);
            let above = above.or_else(|| {
                cx.with(false, |shared| {
                    let entry = shared.core.focus.entry_met(&held.held, met)?;
                    Some(entry.control().window().handle)
                })
            });
            let about = Thing::from(&event);
            node = finding::by_window(cx, about, own_identity, window, above).await?;
        }
        // TODO(port): the application switch and its hooks (ADR 0003,
        // "Extensions").
        let commit = Commit {
            instance,
            focus: Control::of(heard.element, cx),
            walked,
            met,
            end,
            held: held.held,
        };
        let commit = corrected(cx, commit);
        if commit_and_run(cx, node, commit).await == Ran::Stale {
            // Another focus was committed: its watch is not the one pumped.
            pumped = false;
            continue;
        }
        return Ok(());
    }
}

/// `commit`, each control's kind chosen by its parent, and what is above each menu
/// item kept with it.
fn corrected(cx: &Cx, commit: Commit) -> Commit {
    cx.with(false, |shared| {
        let met = shared.core.focus.entries_met(&commit.held, commit.met);
        let met: Vec<_> = met.map(AncestryEntry::control).collect();
        let parent = met.first().and_then(|entry| entry.automation_id());
        commit.under_parents(parent).with_menu_items(&met)
    })
}

/// How many of `most` ancestors are left to take after `taken`; `None` when
/// none is.
fn left_of(most: Steps, taken: usize) -> Option<Steps> {
    let left = most.get().checked_sub(taken)?;
    Steps::new(u8::try_from(left).ok()?)
}

/// The committed focus's watch, kept by the focus job across its pump and
/// judged after it by `still`, ADR 0003's narrow ordering rule, which has no
/// NVDA counterpart.
fn pumped_watch(core: &Core) -> Option<AsOf<Focus, WatchPump>> {
    core.focus.watch_mark()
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

/// Whether a commit ran, or was refused since the ancestry its walk was given
/// was replaced, so that its walk starts again.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Ran {
    Ran,
    Stale,
}

/// Commits the focus, stops all speech when the walk met nothing (NVDA's default
/// `event_foreground`, at a difference level of 1 or less) or else drops the
/// stale focus speech, no longer current (`eventHandler.py` 388 to 400), then runs
/// the `FocusEntered` list for each ancestor entered, outermost first, and
/// the `GainFocus` list. A failure, logged by its entry, ends only its list; a
/// focus executed inside them ends the rest.
///
/// A dialog's text is read just before its own list runs, as NVDA reads it
/// inside the event, once its focus is set (`eventHandler.py` 386 to 419): so
/// while it is read a key is judged by the new focus.
async fn commit_and_run(cx: &mut Cx, found: NodeFound, commit: Commit) -> Ran {
    let cells = Cells::of(&commit);
    let committed = cx.with_turn(true, |shared, turn| {
        let trace = turn.borrow().trace();
        shared.commit_focus(trace, found, commit)
    });
    let Some((lent, expired)) = committed else {
        return Ran::Stale;
    };
    let Lent {
        gained,
        entered,
        level,
        outermost,
    } = lent;
    if !expired.is_empty() {
        cx.with(true, |shared| shared.drop_stale_speech(expired));
    }
    if level == Level::One {
        foreground_steps(cx, outermost).await;
    }
    // What Core says of its start, owed to the first focus, after its cancel
    // and before its speech.
    for said in cx.with(false, |shared| {
        std::mem::take(&mut shared.core.reducer.owed)
    }) {
        cx.say([crate::machinery::speech::Span::of(said)]);
    }
    let counted = gained.1.presented().says_selected_unless_alone();
    let (mut texts, alone) = cells.read(cx, counted).await;
    for (ancestor, data, behaviours) in entered {
        let on = On::Ancestor(ancestor);
        let data = match texts.presented(cx, &on).await {
            Some(presented) => data.presented_as(presented),
            None => data,
        };
        if run_gaining(cx, &on, data, behaviours).await == Gaining::Ended {
            return Ran::Ran;
        }
    }
    let (focus, data, behaviours) = gained;
    let on = On::Focus(focus);
    let data = match texts.presented(cx, &on).await {
        Some(presented) => Gained::new(presented),
        None => data,
    };
    let data = data.told_alone(alone);
    texts.focus_has_its_own_time(cx);
    let _last = run_gaining(cx, &on, data, behaviours).await;
    Ran::Ran
}

/// Whether a commit's events go on after one of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Gaining {
    GoesOn,
    /// A focus executed inside it replaced the commit.
    Ended,
}

/// Runs one of a commit's events, `data` about `on`, whose failure ends only
/// it.
async fn run_gaining<E: Carried>(cx: &mut Cx, on: &On, data: E, behaviours: Behaviours) -> Gaining {
    let number = cx.nesting.number();
    let behaviours = Judged::chosen(behaviours);
    match events::run(cx, on, data, behaviours, Start::Top, number).await {
        Ok(()) | Err(Ended::GaveUp(_)) => Gaining::GoesOn,
        Err(Ended::Refocused(_)) => Gaining::Ended,
    }
}

/// How far the texts of a commit's dialogs are read, and its cells' headers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DialogTexts {
    /// No dialog has had a text to read, and no cell a header.
    NoneRead,
    /// Those met so far were read, all in the job's time.
    Read,
    /// One could not be read in time, so no later one is read, however many
    /// dialogs were entered.
    Skipped,
}

impl DialogTexts {
    /// What the ancestry entry `on` is presented as with its text as its
    /// description, when it is a dialog with none of its own; `None` when it
    /// stays as the commit presented it.
    async fn presented(&mut self, cx: &mut Cx, on: &On) -> Option<Presented> {
        if *self == Self::Skipped {
            return None;
        }
        match object::described(cx, on).await {
            Described::NothingToRead => None,
            Described::Read(presented) => {
                *self = Self::Read;
                presented
            }
            Described::TimeUsedUp => {
                *self = Self::Skipped;
                None
            }
        }
    }

    /// Begins the job's chain of requests again, once a dialog's text or a
    /// cell's headers were asked for, however it was answered: the focus's own event has 11
    /// seconds, however little of the job's time the texts left. So the texts
    /// share the job's first chain and the focus has the second, and there is
    /// no third.
    fn focus_has_its_own_time(self, cx: &mut Cx) {
        match self {
            Self::NoneRead => {}
            Self::Read | Self::Skipped => cx.chain_from(cx.now()),
        }
    }
}

impl Cx {
    /// Writes `review` as the review position of the committed focus, if
    /// `focus` is still its node; otherwise drops it, logging a range as
    /// written for a focus no longer committed.
    pub fn review_to(&mut self, focus: &FocusNode, review: Review) {
        let of = focus.clone();
        self.with_turn(true, |shared, turn| {
            let trace = turn.borrow().trace();
            shared.review_to(trace, &of, review);
        });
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
    pub async fn focus_now(&mut self, node: NodeRef) -> Result<Infallible, Ended> {
        self.descend()?;
        let instance = self.with(false, |shared| shared.core.focus.new_instance());
        let executed = read_and_commit(self, (instance, ToCommit::Now(node)), None).await;
        self.leave();
        executed?;
        self.log(Decision::Refocused(self.running()));
        Err(Ended::Refocused(Refocused::new()))
    }
}

// So a waiting focus job, and what a reaction is lent, hold no `Cx`.
const _: () = {
    const fn sent<T: Send>() {}
    sent::<Job>();
    sent::<FocusHandle>();
    sent::<FocusNode>();
    sent::<AncestorNode>();
    sent::<NodePlan>();
    sent::<KeptNode>();
    sent::<Review>();
};
