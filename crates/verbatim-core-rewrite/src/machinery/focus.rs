//! The focus: the job a UI Automation or MSAA focus becomes, which judges,
//! reads, commits and then runs the `FocusEntered` and `GainFocus` lists, as
//! NVDA's `executeEvent` and `api.setFocusObject` do (`eventHandler.py` 312
//! to 429, `api.py` 80 to 194), the commit's steps, and the reattach job.
//! The focus's record and its kept facts are its record module's, which
//! holds no job. Features never read, find, watch or keep a focus; their
//! handlers are lent it as an [`On::Focus`], judge a kept one only through
//! `Cx::is` and `Cx::still`, and keep a late result about it only through
//! `UnkeptFocus::keep_for`
//! (`books/dev/src/reference/crates/verbatim-core-rewrite.md`, "The focus").

mod candidate;
mod dialogs;
mod foreground;
mod judge;
mod kept;
mod reading;
mod record;
mod with_focus;

pub(in crate::machinery) use with_focus::queue_object_with_focus;

use std::convert::Infallible;

use verbatim_model::objects::FollowGroup;
use verbatim_model::property::TextSummary;
use verbatim_model::{TraceId, UtteranceId};
use verbatim_protocol::peer::StepFailed;
use verbatim_protocol::peer::UiaFocusTell;
use verbatim_protocol::peer::plan::{completion, focus_of};
use verbatim_protocol::peer::step::Found;
use verbatim_protocol::peer::walk::Steps;
use verbatim_protocol::peer::walk_answers::CrossingWalkEnd;
use verbatim_protocol::peer::{
    CoreRef, EventKind, NodeWindow, ProcessKey, ProcessRun, ProgramOf, Token,
};
use verbatim_protocol::peer::{Identity, NodeApi, NodeRef, NotRead, Unanswered};
#[cfg(any(test, feature = "sim"))]
use verbatim_protocol::peer::{PropertyRead, PropertyReads, PropertySet};

#[cfg(test)]
pub(crate) use record::EntryFields;

pub(crate) use record::Place;
pub use record::{AncestorNode, Committed, Focus, FocusCommit, FocusHandle, FocusNode, Review};
use record::{AncestryEntry, Held, Kept, MOST_ANCESTORS, Next, Reach};
pub use record::{ReportedAncestry, ReportedEntry, ReportedFocus};

use super::as_of::AsOf;
use super::commands::{self, SayAllAtPress};
use super::cx::Cx;
use super::event::{Event, EventElement};
use super::events::{self, Ended, Refocused, Start};
use super::failure::{GaveUp, OrEmpty as _};
use super::links::Each;
use super::queue::{Entry, Running};
use super::reducer::{Decision, NotKept, Shared};
use super::settings::AppName;
use super::started::StartedPlace;
use super::thing::{KeptElement, Thing};
use super::tickets::{Awaited, Ticket};
use super::what::{Entered, Gained, On};
use crate::core::Core;
use crate::features::{
    self, AncestryRead, ControlRead, EnteredRead, FocusRead, FocusSlot, FocusTextRead, Placed,
    own_program,
};
use crate::objects::behaviours::{Behaviours, ClassRead, Judged};

pub(super) use candidate::Candidate;
use candidate::gain_drawn;
pub(in crate::machinery) use candidate::{Tests, Unforced, candidate, unforced, window_api};
use dialogs::read_dialogs;
use foreground::foreground_steps;
pub(in crate::machinery) use judge::judge_event;
pub use kept::{FocusPlan, KeptNode, KeptPlan};
#[cfg(test)]
pub(crate) use kept::{action_subject, text_subject};
use reading::{NarrowRule, read_and_commit, read_no_ancestry};

/// What the program's focus read found of the focus a job commits.
#[derive(Debug)]
enum NodeFound {
    /// Its node.
    Node(NodeRef),
    /// No node: its program reports another element focused, or the read
    /// failed.
    Unfound,
    /// No node, since the reader asked ended: the focus is committed
    /// detached, so that the program's new outpost attaches it again.
    ReaderEnded,
}

/// A node as a step answered it, or its API alone, as the listener's
/// answers have it: what tells the API a control was read through.
trait OfApi {
    fn api(&self) -> NodeApi;
}

impl OfApi for NodeRef {
    fn api(&self) -> NodeApi {
        NodeApi::of_held(self)
    }
}

impl OfApi for NodeApi {
    fn api(&self) -> NodeApi {
        *self
    }
}

impl Unnamed {
    /// What is kept of `found`, by its place, and what its behaviours are
    /// chosen from.
    fn of<S: AncestryRead, N: OfApi>(found: Found<S, N>) -> Self {
        let api = found.node.api();
        let (read, placed, class) = found.read.split(found.identity.as_ref(), api);
        Self {
            identity: found.identity,
            window: found.window,
            read,
            placed,
            class,
        }
    }
}

/// A control of the ancestry as read, before the commit names its program.
struct Unnamed {
    identity: Option<Identity>,
    window: NodeWindow,
    read: FocusRead,
    placed: Placed,
    class: ClassRead,
}

/// What a commit writes, besides its node: its entries `Unnamed` as read,
/// then `AncestryEntry`s once the commit has named each one's program.
struct Commit<E = AncestryEntry> {
    focus: E,
    /// What the focus's text says, read beside it by the process that read
    /// its node, none when it has no node or no text: carried to its speech
    /// in [`Gained`], never kept.
    text: Option<TextSummary>,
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

impl Commit<Unnamed> {
    /// The outermost entry read, the 99th ancestor, when the walk took the
    /// most ancestors it may. NVDA logs the object one above it, the 100th
    /// ancestor, which it reads and then drops for the desktop (`api.py` 111
    /// to 124); the walk here does not read that one. The entry's name is left
    /// out: a log carries no content (`docs/design/security-model.md`, L3).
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

    /// Names each entry's program as its answer read it
    /// (`docs/design/protocol.md`, change 19).
    fn named(self, own: ProcessRun) -> Commit {
        let Self {
            focus,
            text,
            walked,
            met,
            end,
            held,
        } = self;
        let entry = |mut unnamed: Unnamed| {
            unnamed.read = own_program::named(unnamed.read, &unnamed.window, own);
            // The window's program, a console window's client, as NVDA
            // names it, not its serving process, which routes requests.
            let app = match &unnamed.window.program {
                ProgramOf::Owner(program) => program.name.clone(),
                ProgramOf::Unreadable | ProgramOf::NotRead => AppName::NotRead,
            };
            AncestryEntry::new(unnamed, app)
        };
        let walked = walked.into_iter();
        Commit {
            focus: entry(focus),
            text,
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
/// foreground steps need it (`docs/design/live-focus.md`, section 6.4,
/// step 1).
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
        commit: Commit<Unnamed>,
    ) -> Option<(Lent, Vec<UtteranceId>)> {
        let never_ending = commit.never_ending();
        let commit = commit.named(self.core.own);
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
                self.reach(trace, handle, node)
            }
            NodeFound::Unfound | NodeFound::ReaderEnded => Reach::Unfound,
        };
        let committed = self.core.commit(next, commit, reach);
        if ended {
            self.core.focus.detach();
        }
        Some(committed)
    }

    /// The focus a write commits, as the event control `handle`, found as
    /// `node`, watched.
    fn reach(&mut self, trace: TraceId, handle: FocusHandle, node: NodeRef) -> Reach {
        let each: Each = Box::new(move |tell| {
            let event = Event::followed(tell, On::Focus(handle.clone()));
            Some(events::Job::new(event).into())
        });
        let watch = self.watch(trace, &node, FollowGroup::Base, each);
        Reach::Watched {
            node,
            watch,
            review: Review::Unset,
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
        let reach = self.reach(trace, next.handle(identity, node.clone()), node);
        self.core.focus.reattach(next, reach);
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
        let commit = fixture_commit(&self.focus, (NodeApi::Uia, window), Vec::new());
        let reach = match reach {
            Some((node, watch)) => Reach::Watched {
                node,
                watch,
                review: Review::Unset,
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
        let commit = fixture_commit(&self.focus, focus, ancestors);
        let next = self.focus.next(&commit);
        let next = next.expect("the ancestry it was given is the one held, in this step");
        // A fixture's commit drops no stale speech: no job's speech awaits it.
        let _expired = self.commit(next, commit, Reach::Unfound);
    }
}

/// A commit no reader read, of the ancestry `focus` holds now: the focus
/// `focused` and its ancestors `ancestors`, nearest first, each of its API in
/// its window, with no identity and nothing read.
#[cfg(any(test, feature = "sim"))]
#[expect(clippy::expect_used, reason = "every property is answered")]
fn fixture_commit(
    focus: &Focus,
    focused: (NodeApi, NodeWindow),
    ancestors: Vec<(NodeApi, NodeWindow)>,
) -> Commit {
    let entry = |(api, window): (NodeApi, NodeWindow)| {
        let nothing = ControlRead::PROPERTIES.iter().map(|id| PropertyRead {
            id: *id,
            value: Ok(None),
        });
        let read = ControlRead::parse(PropertyReads(nothing.collect()));
        let read = read.expect("every property answered");
        let (read, placed, class) = read.split(None, api);
        // Core holds no program's name, and no listener told this window's:
        // it names none.
        let app = AppName::NotRead;
        let unnamed = Unnamed {
            identity: None,
            window,
            read,
            placed,
            class,
        };
        AncestryEntry::new(unnamed, app)
    };
    let walked = ancestors
        .into_iter()
        .map(|each| (entry(each), Kept::Unkept));
    Commit {
        walked: walked.collect(),
        focus: entry(focused),
        text: None,
        met: None,
        end: CrossingWalkEnd::Exhausted,
        held: focus.held().held,
    }
}

/// The focus jobs: what a UI Automation focus becomes, what the drain
/// chose of the MSAA focuses and foregrounds, and a detached focus attached
/// again at its program's new outpost.
#[derive(Debug)]
pub struct Job(Kind);

#[derive(Debug)]
enum Kind {
    Gain(Box<Event<EventElement>>),
    /// An MSAA object, or the object with the focus, that a path queued
    /// as NVDA queues `gainFocus` on an object it built: its node, read
    /// with its ancestors at the job's turn (`docs/design/live-focus.md`,
    /// section 13.2). With the kind of the event it was chosen from, `None`
    /// for the object with the focus.
    Drawn(NodeRef, Option<EventKind>),
    Reattach(ProcessRun),
    Initial,
    Fake,
}

impl KeptElement for EventElement {
    fn kept_element(&self) -> Option<&EventElement> {
        Some(self)
    }
}

impl Job {
    /// The focus job of `tell`, a UI Automation focus on the element of
    /// `token`.
    pub(in crate::machinery) fn of_focus(tell: UiaFocusTell, token: CoreRef<Token>) -> Self {
        let element = EventElement::new(token, Some(tell.element.identity()));
        Self(Kind::Gain(Box::new(Event::of_focus(tell, element))))
    }

    /// Attaches a focus detached on `run` again, once `run`'s new outpost is
    /// up (`docs/design/protocol.md`, change 1).
    pub(in crate::machinery) const fn reattach(run: ProcessRun) -> Self {
        Self(Kind::Reattach(run))
    }

    /// The focus job of the object of `node`, NVDA's object queued with
    /// `gainFocus` (`IAccessibleHandler/__init__.py` 782): read with its
    /// ancestors at its turn, as `doPreGainFocus` reads them
    /// (`eventHandler.py` 386). `event` is the kind of the event it was
    /// chosen from, if one named it.
    pub(in crate::machinery) const fn drawn(node: NodeRef, event: Option<EventKind>) -> Self {
        Self(Kind::Drawn(node, event))
    }

    /// NVDA's `_setInitialFocus` (`core.py` 422 to 435), which the reducer
    /// queues once as it starts (`docs/design/live-focus.md`, section 6.9).
    pub(in crate::machinery) const fn initial() -> Self {
        Self(Kind::Initial)
    }

    /// NVDA's `_fakeFocus` (`IAccessibleHandler/__init__.py` 990 to 1002),
    /// which a menu or switch end with no valid focus queues 50 ms later.
    pub(in crate::machinery) const fn fake() -> Self {
        Self(Kind::Fake)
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
            Kind::Gain(_) | Kind::Drawn(..) => "focus",
            Kind::Reattach(_) => "reattach",
            Kind::Initial => "initial focus",
            Kind::Fake => "fake focus",
        }
    }

    fn about(&self) -> (Option<EventKind>, StartedPlace) {
        match &self.0 {
            Kind::Gain(event) => (Some(event.kind()), StartedPlace::of_event(event)),
            Kind::Drawn(node, event) => (*event, StartedPlace::of_node(node)),
            Kind::Reattach(run) => (None, StartedPlace::Program(ProcessKey::Run(*run))),
            // Each finds the focus at its turn.
            Kind::Initial | Kind::Fake => (None, StartedPlace::Nowhere),
        }
    }

    fn run(self, cx: Cx) -> Running {
        match self.0 {
            Kind::Gain(event) => Box::pin(gain_element(cx, *event)),
            Kind::Drawn(node, _) => Box::pin(gain_drawn(cx, node)),
            Kind::Reattach(run) => Box::pin(reattach(cx, run)),
            Kind::Initial => Box::pin(with_focus::initial(cx)),
            Kind::Fake => Box::pin(with_focus::fake(cx)),
        }
    }
}

/// A focus detached on `run` becomes live again, silently, when `run`'s new
/// outpost reports the same element focused: only its node is found again,
/// under a new commit's number, so that nothing held across a wait writes
/// into it. Nothing is spoken, announced or told to the profiles.
async fn reattach(mut cx: Cx, run: ProcessRun) -> Result<(), GaveUp> {
    let detached = cx.read_for(|core, run| core.focus.detached_on(*run), run);
    let Some(detached) = detached else {
        return Ok(());
    };
    let found = cx.ask_prepared(detached.asked(), focus_of::<()>()).await;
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
async fn gain_element(mut cx: Cx, event: Event<EventElement>) -> Result<(), GaveUp> {
    let element = event.object();
    // Whether this job ran the committed focus's waiting watch items: once
    // at most, so a pumped item that moves the focus starts it again once.
    let mut pumped = false;
    loop {
        let held = cx.read(|core| core.focus.held());
        // The read, its walk stopping at the ancestry held or at an MSAA
        // window.
        let heard =
            cx.read_focus_event::<ControlRead, EnteredRead>(element, held.stop(MOST_ANCESTORS));
        let heard = heard.await?;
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
            .map(|found| (Unnamed::of(found), Kept::Unkept))
            .collect();
        let mut end = ancestry.end;
        // The program's focus, with the walk on through MSAA when the
        // listener's ended at an MSAA window (ADR 0003, "A UI Automation
        // focus read"); a completion that fails leaves the listener's part,
        // which meets nothing.
        let mut found = None;
        if let CrossingWalkEnd::Msaa(window) = end
            && let Some(left) = left_of(MOST_ANCESTORS, walked.len())
        {
            end = CrossingWalkEnd::Exhausted;
            let asked = completion::<FocusTextRead, EnteredRead>(window, held.stop(left));
            match cx.ask_prepared(Thing::from(&event), asked).await {
                Ok(completed) => {
                    if let Ok(ancestry) = completed.ancestors {
                        let ancestors = ancestry.nodes.into_iter();
                        walked.extend(ancestors.map(|found| {
                            let node = Kept::Node(found.node.clone());
                            (Unnamed::of(found), node)
                        }));
                        end = ancestry.end;
                    }
                    let focus = completed
                        .focus
                        .map(|found| (found.identity, found.node, found.read));
                    found = Some(focus.map_err(NotRead::Step));
                }
                Err(why @ (Unanswered::NotResponding | Unanswered::Left)) => {
                    return Err(why.into());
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
        // The node: the program's focus, when it is the element read.
        // TODO(port): find the element by its path first (ADR 0001, "The outpost's
        // own element"); until then a focus has no node when its program reports
        // another element as focused, as Start's search results do.
        let found = if let Some(found) = found {
            found
        } else {
            let asked = cx.ask_prepared(Thing::from(&event), focus_of::<FocusTextRead>());
            let found = asked.await;
            found.map(|found| (found.identity, found.node, found.read))
        };
        // The text is the program's focus's, said only when that is the
        // element read: another element's text is not the focus's.
        let mut text = None;
        let node = match found {
            Ok((identity, node, read)) => match (&identity, &heard.element.identity) {
                (Some(focused), Some(heard)) if focused.is(heard) => {
                    text = read.summary();
                    NodeFound::Node(node)
                }
                _ => NodeFound::Unfound,
            },
            Err(NotRead::Unanswered(why @ (Unanswered::NotResponding | Unanswered::Left))) => {
                return Err(why.into());
            }
            Err(NotRead::Unanswered(Unanswered::ReaderEnded)) => NodeFound::ReaderEnded,
            Err(
                NotRead::Unanswered(Unanswered::NotThere | Unanswered::Malformed)
                | NotRead::Step(
                    StepFailed::NotThere | StepFailed::Failed(_) | StepFailed::Refused(_),
                ),
            ) => NodeFound::Unfound,
        };
        // TODO(port): the application switch and its hooks (ADR 0003,
        // "Extensions").
        let mut commit = Commit {
            focus: Unnamed::of(heard.element),
            text,
            walked,
            met,
            end,
            held: held.held,
        };
        let focus_node = match &node {
            NodeFound::Node(node) => Some(node.clone()),
            NodeFound::Unfound | NodeFound::ReaderEnded => None,
        };
        read_dialogs(&mut cx, &mut commit, focus_node.as_ref()).await?;
        if commit_and_run(&mut cx, node, commit).await == Ran::Stale {
            // Another focus was committed: its watch is not the one pumped.
            pumped = false;
            continue;
        }
        return Ok(());
    }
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
async fn commit_and_run(cx: &mut Cx, found: NodeFound, commit: Commit<Unnamed>) -> Ran {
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
    // The recording's announcement, owed to the first focus, after its
    // cancel and before its speech (`docs/design/recording.md`, 7.6).
    if let Some(said) = cx.with(false, |shared| shared.recording.take()) {
        cx.say([crate::machinery::speech::Span::message(said)]);
    }
    let (focus, gained, behaviours) = gained;
    let entered = entered
        .into_iter()
        .map(|(ancestor, data, behaviours)| (On::Ancestor(ancestor), data.into(), behaviours));
    let gained = (On::Focus(focus), gained.into(), behaviours);
    for (on, what, behaviours) in entered.chain([gained]) {
        let number = cx.nesting.number();
        let behaviours = Judged::chosen(behaviours);
        match events::run(cx, &on, what, behaviours, Start::Top, number).await {
            Ok(()) | Err(Ended::GaveUp(_)) => {}
            Err(Ended::Refocused(_)) => return Ran::Ran,
        }
    }
    Ran::Ran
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
        let executed = read_and_commit(self, node, NarrowRule::Skipped).await;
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
