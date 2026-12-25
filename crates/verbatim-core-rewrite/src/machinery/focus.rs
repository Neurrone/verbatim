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
mod judge;
mod kept;
mod reading;
mod record;
mod text;
mod with_focus;

pub(in crate::machinery) use with_focus::queue_object_with_focus;

use std::convert::Infallible;

use verbatim_model::objects::FollowGroup;
use verbatim_model::{Backend, TraceId, UtteranceId};
use verbatim_protocol::peer::UiaFocusTell;
use verbatim_protocol::peer::batch::Redirect;
use verbatim_protocol::peer::plan::{completion, focus_of, of_msaa_event};
use verbatim_protocol::peer::walk::Steps;
use verbatim_protocol::peer::walk_answers::CrossingWalkEnd;
use verbatim_protocol::peer::{
    CoreRef, EventKind, NodeWindow, ProcessKey, ProcessRun, ProgramOf, Token,
};
use verbatim_protocol::peer::{Identity, NodeRef, NotRead, Unanswered};
#[cfg(any(test, feature = "sim"))]
use verbatim_protocol::peer::{NodeApi, step::Found};
#[cfg(any(test, feature = "sim"))]
use verbatim_protocol::peer::{PropertyRead, PropertyReads, PropertySet};

#[cfg(test)]
pub(crate) use record::EntryFields;

pub use record::{
    AncestorNode, CaretFocus, Committed, Focus, FocusCommit, FocusHandle, FocusNode, Review,
    SoughtFocus,
};
use record::{AncestryEntry, Held, Kept, LastSelection, MOST_ANCESTORS, Next, Reach};
pub(crate) use record::{Compared, Place, Words};
pub use record::{ReportedAncestry, ReportedEntry, ReportedFocus};

use super::as_of::AsOf;
use super::commands::{self, SayAllAtPress};
use super::cx::Cx;
use super::event::{Event, EventElement};
use super::events::{self, Ended, Refocused, Start};
use super::failure::{GaveUp, OrEmpty as _};
use super::links::Watcher;
use super::object::{self, Described, Object};
use super::queue::{Entry, Running};
use super::reducer::{Decision, NotKept, Shared};
use super::settings::AppName;
use super::started::StartedPlace;
use super::thing::{KeptElement, Thing};
use super::tickets::{Awaited, Ticket};
use super::what::{Entered, Gained, On, What};
use crate::core::Core;
use crate::features::announcement::Presented;
use crate::features::{self, EnteredRead, FocusSlot, FocusedRead};
use crate::objects::behaviours::{Behaviours, Judged};

pub(super) use candidate::Candidate;
use candidate::gain_drawn;
pub(in crate::machinery) use candidate::{Tests, Unforced, candidate, unforced, window_api};
use cells::Cells;
use finding::NodeFound;
use foreground::foreground_steps;
pub(in crate::machinery) use instance::Instance;
pub(in crate::machinery) use judge::judge_event;
pub use kept::{FocusPlan, KeptNode, KeptPlan};
#[cfg(test)]
pub(crate) use kept::{action_subject, text_subject};
use reading::{NarrowRule, read_and_commit, read_no_ancestry};
pub(crate) use text::FocusText;

/// What a commit writes, besides its node: its entries [`Object`]s as read,
/// then `AncestryEntry`s once they are committed.
struct Commit<E = AncestryEntry> {
    /// Which focus it commits.
    instance: Instance,
    focus: E,
    /// The ancestors walked, nearest first, each with its node.
    walked: Vec<(E, Kept)>,
    /// The place in the held ancestry of the entry the walk met.
    met: Option<usize>,
    /// Where the walk ended.
    end: CrossingWalkEnd,
    /// The places of the ancestry the walk was given, which the commit refuses
    /// once another commit replaced that ancestry.
    held: AsOf<Focus, Held>,
}

impl Commit<Object> {
    /// The commit, each control's kind chosen again by its parent's automation id:
    /// the next control's up, and the last's that of the entry the walk met,
    /// `met`. A walk that ended short of a control's parent leaves its parent
    /// unknown.
    fn under_parents(self, met: Option<&str>) -> Self {
        let above = self.walked.iter().map(|(object, _)| object.automation_id());
        let above: Vec<_> = above.chain([met]).map(|id| id.map(str::to_owned)).collect();
        let mut above = above.iter().map(Option::as_deref);
        let mut under = |object: Object| object.under(above.next().flatten());
        Self {
            focus: under(self.focus),
            walked: self
                .walked
                .into_iter()
                .map(|(object, kept)| (under(object), kept))
                .collect(),
            ..self
        }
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
            program: last.window.program.clone(),
        })
    }

    /// Its entries, each program named as its answer read it.
    fn entries(self) -> Commit {
        let Self {
            instance,
            focus,
            walked,
            met,
            end,
            held,
        } = self;
        let entry = |object: Object| {
            // The window's program, a console window's client, as NVDA
            // names it, not its serving process, which routes requests.
            let app = match &object.window.program {
                ProgramOf::Owner(program) => program.name.clone(),
                ProgramOf::Unreadable | ProgramOf::NotRead => AppName::NotRead,
            };
            AncestryEntry::new(object, app)
        };
        let walked = walked.into_iter();
        Commit {
            instance,
            focus: entry(focus),
            walked: walked.map(|(each, kept)| (entry(each), kept)).collect(),
            met,
            end,
            held,
        }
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
    outermost: (Option<Identity>, NodeWindow),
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
    /// review position, naming each entry's program as its answer read it;
    /// detached once committed when the reader asked for its node ended.
    /// `None`, with nothing written, when the ancestry its walk was given is no
    /// longer the one held.
    fn commit_focus(
        &mut self,
        trace: TraceId,
        found: NodeFound,
        commit: Commit<Object>,
    ) -> Option<(Lent, Vec<UtteranceId>)> {
        let never_ending = commit.never_ending();
        let commit = commit.entries();
        let Some(next) = self.core.focus.next(&commit) else {
            self.log_of(trace, Decision::NotFocused(NotKept::Walk));
            return None;
        };
        if let Some(never_ending) = never_ending {
            self.log_of(trace, never_ending);
        }
        let ended = matches!(found, NodeFound::ReaderEnded);
        let reach = match found {
            NodeFound::Node(node) => {
                let handle = next.handle(commit.focus.identity(), node.clone());
                self.reach(trace, handle, node, LastSelection::Off)
            }
            NodeFound::Unfound | NodeFound::ReaderEnded => Reach::Unfound,
            NodeFound::Unanswered => Reach::Unanswered(None),
        };
        let committed = self.core.commit(next, commit, reach);
        if ended {
            self.core.focus.detach();
        }
        Some(committed)
    }

    /// The focus a write commits, as the event control `handle`, found as
    /// `node`, watched.
    fn reach(
        &mut self,
        trace: TraceId,
        handle: FocusHandle,
        node: NodeRef,
        selection: LastSelection,
    ) -> Reach {
        let watch = self.watch(trace, &node, FollowGroup::Base, Watcher::Focus(handle));
        Reach::Watched {
            node,
            watch,
            review: Review::Unset,
            selection,
        }
    }

    /// The focus of the commit `detached`, held detached, is attached again
    /// at `node` when its program reports it, `identity`, focused; otherwise
    /// nothing changes.
    fn reattach(
        &mut self,
        trace: TraceId,
        detached: &AsOf<Focus, NodeWindow>,
        identity: Option<Identity>,
        node: NodeRef,
    ) {
        let Some(next) = self.core.focus.next_reattach(detached, identity.as_ref()) else {
            return;
        };
        let reach = self.reach(
            trace,
            next.handle(identity, node.clone()),
            node,
            LastSelection::STARTED,
        );
        self.core.focus.reattach(next, reach);
    }

    /// The search for the node of the focus `sought` ended with `node`, or
    /// with the answer that it has none: its node, watched, when it was found
    /// and the focus is still that one. It writes no new focus.
    fn found(
        &mut self,
        trace: TraceId,
        sought: &SoughtFocus,
        node: Option<NodeRef>,
    ) -> Option<FocusNode> {
        if !self.core.focus.still_sought(sought) {
            return None;
        }
        let Some(node) = node else {
            self.core.focus.sought_ends(Reach::Unfound);
            return None;
        };
        let handle = sought.found(node.clone());
        let reach = self.reach(trace, handle, node, LastSelection::STARTED);
        self.core.focus.sought_ends(reach);
        self.core.focus.node()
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
        let before = (self.focus.committed()).then(|| self.focus.app_names().cloned().collect());
        let kept = self.focus.menu_item_under(&commit.focus);
        let lent = self.focus.commit(next, commit, reach);
        let say_all = matches!(commands::say_all_reads(self), SayAllAtPress::Running(_));
        if let Some(focus) = self.focus.app_names().next() {
            self.settings.committed(before, focus, say_all);
        }
        (
            lent,
            self.focus
                .expired(&self.utterances, kept.as_ref(), &self.foreground),
        )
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
            (&mut self.focus, self.own),
            (NodeApi::Uia, window),
            Vec::new(),
        );
        let reach = match reach {
            Some((node, watch)) => Reach::Watched {
                node,
                watch,
                review: Review::Unset,
                selection: LastSelection::Off,
            },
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
        let commit = fixture_commit((&mut self.focus, self.own), focus, ancestors);
        let next = self.focus.next(&commit);
        let next = next.expect("the ancestry it was given is the one held, in this step");
        // A fixture's commit drops no stale speech: no job's speech awaits it.
        let _expired = self.commit(next, commit, Reach::Unfound);
    }
}

/// A commit no reader read, in Core's process `own`, of the ancestry `focus`
/// holds now: the focus `focused` and its ancestors `ancestors`, nearest first,
/// each of its API in its window, with no identity and nothing read.
#[cfg(any(test, feature = "sim"))]
#[expect(clippy::expect_used, reason = "every property is answered")]
fn fixture_commit(
    (focus, own): (&mut Focus, ProcessRun),
    focused: (NodeApi, NodeWindow),
    ancestors: Vec<(NodeApi, NodeWindow)>,
) -> Commit {
    let entry = |(api, window): (NodeApi, NodeWindow)| {
        let nothing = FocusedRead::PROPERTIES.iter().map(|id| PropertyRead {
            id: *id,
            value: Ok(None),
        });
        let read = FocusedRead::parse(PropertyReads(nothing.collect()));
        let read = read.expect("every property answered");
        // Core holds no program's name, and no listener told this window's:
        // it names none.
        let app = AppName::NotRead;
        let found = Found {
            node: api,
            window,
            identity: None,
            read,
        };
        AncestryEntry::new(Object::of(found, own), app)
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
    /// with the focus.
    Drawn(
        Instance,
        #[serde(with = "crate::machinery::saved::held")] NodeRef,
        Option<EventKind>,
    ),
    /// What the search made again for the node of a focus whose program stopped
    /// answering found.
    Searched(finding::Searched),
    Reattach(ProcessRun),
    Initial,
    Fake,
    Retake,
}

impl KeptElement for EventElement {
    fn kept_element(&self) -> Option<&EventElement> {
        Some(self)
    }
}

impl Job {
    /// The focus job of `tell`, a UI Automation focus on the element of
    /// `token`, queued as `instance`.
    pub(in crate::machinery) fn of_focus(
        instance: Instance,
        tell: UiaFocusTell,
        token: CoreRef<Token>,
    ) -> Self {
        let element = EventElement::new(token, Some(tell.element.identity()));
        Self(Kind::Gain(
            instance,
            Box::new(Event::of_focus(tell, element)),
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
    /// chosen from, if one named it, and `instance` what it is queued as.
    pub(in crate::machinery) const fn drawn(
        instance: Instance,
        node: NodeRef,
        event: Option<EventKind>,
    ) -> Self {
        Self(Kind::Drawn(instance, node, event))
    }

    /// NVDA's `_setInitialFocus` (`core.py` 422 to 435), which the reducer
    /// queues once as it starts.
    pub(in crate::machinery) const fn initial() -> Self {
        Self(Kind::Initial)
    }

    /// NVDA's `_fakeFocus` (`IAccessibleHandler/__init__.py` 990 to 1002),
    /// which a menu or switch end with no valid focus queues 50 ms later.
    pub(in crate::machinery) const fn fake() -> Self {
        Self(Kind::Fake)
    }

    /// The focus read again, which the reducer queues once a listener that
    /// replaced another is registered (ADR 0003, "Limits accepted").
    pub(in crate::machinery) const fn retake() -> Self {
        Self(Kind::Retake)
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
            Kind::Gain(..) | Kind::Drawn(..) => "focus",
            Kind::Searched(_) => "focus search",
            Kind::Reattach(_) => "reattach",
            Kind::Initial => "initial focus",
            Kind::Fake => "fake focus",
            Kind::Retake => "focus retake",
        }
    }

    fn about(&self) -> (Option<EventKind>, StartedPlace) {
        match &self.0 {
            Kind::Gain(_, event) => (Some(event.kind()), StartedPlace::of_event(event)),
            Kind::Drawn(_, node, event) => (*event, StartedPlace::of_node(node)),
            Kind::Reattach(run) => (None, StartedPlace::Program(ProcessKey::Run(*run))),
            // Each finds the focus at its turn.
            Kind::Searched(_) | Kind::Initial | Kind::Fake | Kind::Retake => {
                (None, StartedPlace::Nowhere)
            }
        }
    }

    fn run(self, mut cx: Cx) -> Running {
        match self.0 {
            Kind::Gain(instance, event) => Box::pin(async move {
                let gained = gain_element(&mut cx, instance, *event).await;
                or_gave_up(&mut cx, instance, gained)
            }),
            Kind::Drawn(instance, node, _) => Box::pin(async move {
                let gained = gain_drawn(&mut cx, instance, node).await;
                or_gave_up(&mut cx, instance, gained)
            }),
            Kind::Searched(searched) => Box::pin(searched.run(cx)),
            Kind::Reattach(run) => Box::pin(reattach(cx, run)),
            Kind::Initial => Box::pin(with_focus::initial(cx)),
            Kind::Fake => Box::pin(with_focus::fake(cx)),
            Kind::Retake => Box::pin(with_focus::retake(cx)),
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
    let asked = match api {
        Backend::Uia => focus_of::<()>(),
        Backend::Msaa => {
            of_msaa_event::<()>(with_focus::client(detached.window()), Redirect::FocusChain)
        }
    };
    let found = cx.ask_prepared(detached.asked(), asked).await;
    let Ok(found) = found else {
        return Ok(());
    };
    cx.with_turn(true, |shared, turn| {
        let trace = turn.borrow().trace();
        shared.reattach(trace, &detached, found.identity, found.node);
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
    let own = cx.read(object::own);
    // Whether this job ran the committed focus's waiting watch items: once
    // at most, so a pumped item that moves the focus starts it again once.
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
            .map(|found| (Object::of(found, own), Kept::Unkept))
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
                            (Object::of(found, own), node)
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
            let above = walked.first().map(|(object, _)| object.window.handle);
            let above = above.or_else(|| {
                cx.with(false, |shared| {
                    shared.core.focus.window_met(&held.held, met)
                })
            });
            let about = Thing::from(&event);
            node = finding::by_window(cx, about, own_identity, window, above).await?;
        }
        // TODO(port): the application switch and its hooks (ADR 0003,
        // "Extensions").
        let commit = Commit {
            instance,
            focus: Object::of(heard.element, own),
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

/// `commit`, each control's kind chosen by its parent.
fn corrected(cx: &Cx, commit: Commit<Object>) -> Commit<Object> {
    let met = cx.with(false, |shared| {
        let focus = &shared.core.focus;
        focus.automation_id_met(&commit.held, commit.met)
    });
    commit.under_parents(met.as_deref())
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
async fn commit_and_run(cx: &mut Cx, found: NodeFound, commit: Commit<Object>) -> Ran {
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
        cx.say([crate::machinery::speech::Span::new(said)]);
    }
    let counted = gained.1.presented().says_selected_unless_alone();
    let (mut texts, alone) = cells.read(cx, counted).await;
    for (ancestor, data, behaviours) in entered {
        let on = On::Ancestor(ancestor);
        let data = match texts.presented(cx, &on).await {
            Some(presented) => data.presented_as(presented),
            None => data,
        };
        if run_gaining(cx, &on, data.into(), behaviours).await == Gaining::Ended {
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
    let _last = run_gaining(cx, &on, data.into(), behaviours).await;
    Ran::Ran
}

/// Whether a commit's events go on after one of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Gaining {
    GoesOn,
    /// A focus executed inside it replaced the commit.
    Ended,
}

/// Runs one of a commit's events, `what` about `on`, whose failure ends only
/// it.
async fn run_gaining(cx: &mut Cx, on: &On, what: What, behaviours: Behaviours) -> Gaining {
    let number = cx.nesting.number();
    let behaviours = Judged::chosen(behaviours);
    match events::run(cx, on, what, behaviours, Start::Top, number).await {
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
        let executed = read_and_commit(self, (instance, node), NarrowRule::Skipped).await;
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
    sent::<FocusPlan>();
    sent::<KeptNode>();
    sent::<KeptPlan>();
    sent::<Review>();
};
