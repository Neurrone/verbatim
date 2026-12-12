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

mod record;
mod with_focus;

pub(in crate::machinery) use with_focus::queue_object_with_focus;

use std::convert::Infallible;
use std::marker::PhantomData;

use verbatim_model::class::by_classes;
use verbatim_model::event_kind::EventKind;
use verbatim_model::objects::{FollowGroup, MsaaIds};
use verbatim_model::property::{PropertyId, PropertyValue};
use verbatim_model::{Backend, Role, State, UtteranceId};
use verbatim_protocol::peer::NoAnswer;
use verbatim_protocol::peer::PropertySet;
use verbatim_protocol::peer::Tell;
use verbatim_protocol::peer::batch::{MAX_DEPTH, Redirect, StepRefusal, Subject, WalkEnd};
use verbatim_protocol::peer::batch::{Point, PointOf, StepPlace};
use verbatim_protocol::peer::plan::{Prepared, completion, focus_of, of_msaa_event};
use verbatim_protocol::peer::step::{Ancestors, Found, GivesNodes, Line, Read as ReadStep, Step};
use verbatim_protocol::peer::window::WindowFacts;
use verbatim_protocol::peer::{
    ActionNodeRef, Earlier, MsaaNodeRef, TextNodeRef, UiaNodeRef, WindowNodeRef,
};
use verbatim_protocol::peer::{
    Answers, Asks, Handle, Identity, NoPlace, NodeRef, NotRead, Plan, Unanswered,
};
use verbatim_protocol::peer::{Failure, StepFailed};
use verbatim_protocol::peer::{NodeWindow, ProcessRun, ProgramOf, Told};
use verbatim_protocol::peer::{PropertyRead, PropertyReads, SetMismatch};
use verbatim_protocol::peer::{property_set, props};

#[cfg(test)]
pub(crate) use record::EntryFields;

pub(crate) use record::Place;
pub use record::{AncestorNode, Committed, Focus, FocusCommit, FocusHandle, FocusNode, Review};
use record::{Held, Kept, LineEntry, Next, Reach};
pub use record::{ReportedEntry, ReportedLine};

use super::acceptance::{Acceptance, Background, Named, Requested, should_accept};
use super::as_of::AsOf;
use super::commands::{self, SayAllAtPress};
use super::cx::Cx;
use super::event::{self, Event, EventElement};
use super::events::{self, Ended, Refocused, Start};
use super::failure::{GaveUp, OrEmpty as _};
use super::links::Each;
use super::queue::last_focus::{CaretTarget, LastQueuedFocus, QueuedFocus, RootWindow};
use super::queue::{Entry, Running};
use super::reducer::{Decision, NoDialogText, NoObject, NotKept, Refusal, Shared};
use super::settings::AppName;
use super::thing::{KeptElement, Thing};
use super::tickets::{Awaited, Ticket};
use super::what::{Entered, Gained, On};
use super::work::{FocusWindowRead, Shell, StartWindow};
use crate::core::Core;
use crate::features::announcement::dialog;
use crate::features::behaviours::{self, Behaviours, ClassRead, Is, Judged, Rules};
use crate::features::{
    self, CandidateRead, CaretRead, ControlRead, EnteredRead, FocusRead, FocusSlot, LineRead,
    Placed, own_program,
};

/// Say-all's node: the node of a committed focus without the number of its
/// commit, so that no code judges the focus by it. Only
/// [`FocusNode::keep`] makes one (`xtask`'s sealing check). It is NVDA's
/// `self.reader.obj` (`speech/sayAll.py` 240 to 249), the object say-all
/// reads until it stops, whatever is focused since.
#[derive(Debug)]
pub struct KeptNode {
    node: NodeRef,
}

/// A question about the node a [`KeptNode`] keeps: a plan whose steps name
/// the node through [`KeptPlan::about`]. Made only by [`KeptNode::plan`].
#[derive(Debug)]
pub struct KeptPlan {
    node: NodeRef,
    plan: Plan,
}

/// A question about the focus: a plan whose steps name the focus's node
/// through [`FocusPlan::about`]. Made only by [`FocusNode::plan`].
#[derive(Debug)]
pub struct FocusPlan {
    focus: FocusNode,
    plan: Plan,
}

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

impl Unnamed {
    /// What is kept of `found`, by its place, and what its behaviours are
    /// chosen from.
    fn of<S: LineRead, N>(found: Found<S, N>) -> Self {
        let (read, placed, class) = found.read.split(found.identity.as_ref());
        Self {
            identity: found.identity,
            window: found.window,
            read,
            placed,
            class,
        }
    }
}

/// What becomes of a listener's tell as it arrives
/// (`docs/design/live-focus.md`, section 6.2).
#[derive(Debug)]
pub(super) enum Arrival {
    /// Refused, so: logged on the tell's trace, and no entry is made.
    Dropped(Refusal),
    /// Its window read broke the reader's rule: logged
    /// `Dropped(ReaderBroke)`, and no entry is made.
    Broken,
    /// A UI Automation focus whose tell broke the listener's caching rule:
    /// logged as a defect, and no entry is made.
    Uncached,
    /// Queued as an event.
    Event,
    /// Queued as a focus, which becomes the last queued focus as it joins.
    Focus(QueuedFocus),
    /// An MSAA event, of these ids: into the unsorted events, judged at the
    /// drain.
    Unsorted(MsaaIds),
}

/// Judges a listener's `tell` as it arrives, against the last queued focus
/// `last`, in NVDA's order (`UIAHandler/__init__.py` 874 to 958 for a UI
/// Automation focus; `IAccessibleHandler/internalWinEventHandler.py` 192 for
/// every MSAA event, which the drain judges). The listener's callback drops
/// were made before it told.
pub(in crate::machinery) fn judge_arrival(
    tell: &Tell,
    last: &LastQueuedFocus,
    background: Background,
    requested: &Requested,
) -> Arrival {
    if let Told::Msaa(ids) = tell.object {
        return match tell.kind {
            // Not the limiter's: the machinery's own, and the consoles',
            // whose events NVDA takes by a hook of their own.
            EventKind::Destroy
            | EventKind::HungWindow
            | EventKind::ShellForeground
            | EventKind::ConsoleCaret
            | EventKind::ConsoleUpdateRegion
            | EventKind::ConsoleUpdateSimple
            | EventKind::ConsoleUpdateScroll
            | EventKind::ConsoleLayout => Arrival::Event,
            // Every other winEvent goes through the limiter
            // (`internalWinEventHandler.py` 185 to 193); a UI Automation
            // kind told of an MSAA object, but for a focus, which
            // `Event::well_formed` refuses first, is judged in the drain as
            // any generic event.
            EventKind::MsaaFocus
            | EventKind::Foreground
            | EventKind::MenuStart
            | EventKind::MenuEnd
            | EventKind::PopupStart
            | EventKind::PopupEnd
            | EventKind::SwitchEnd
            | EventKind::DesktopSwitch
            | EventKind::Alert
            | EventKind::NameChange
            | EventKind::ValueChange
            | EventKind::StateChange
            | EventKind::DescriptionChange
            | EventKind::Selection
            | EventKind::SelectionAdd
            | EventKind::SelectionRemove
            | EventKind::SelectionWithin
            | EventKind::Show
            | EventKind::Hide
            | EventKind::SystemCaret
            | EventKind::UiaFocus
            | EventKind::UiaMenuOpened
            | EventKind::UiaElementSelected
            | EventKind::UiaWindowOpened
            | EventKind::UiaNotification
            | EventKind::UiaProgress
            | EventKind::UiaPropertyChanged
            | EventKind::UiaTextChanged
            | EventKind::UiaTextSelectionChanged
            | EventKind::TerminalChanged => Arrival::Unsorted(ids),
        };
    }
    // The reader broke its own rule reading the window: nothing of it is
    // judged.
    if matches!(tell.window, Err(NoAnswer::Defect)) {
        return Arrival::Broken;
    }
    let named = Named::of(tell.kind, &tell.payload);
    // A UI Automation window's facts, as the listener read them: a walk
    // with no answer gives no window (section 6.1's table).
    let facts = match &tell.window {
        Ok(Some(facts)) => Some(facts.as_ref()),
        Ok(None) | Err(NoAnswer::Gone | NoAnswer::Failed(_) | NoAnswer::Defect) => None,
    };
    let accepted = || should_accept(named, facts, background, requested);
    if tell.kind != EventKind::UiaFocus {
        return match accepted() {
            Acceptance::Accepted(_) => Arrival::Event,
            Acceptance::Refused(why) => Arrival::Dropped(Refusal::Acceptance(why)),
        };
    }
    let Told::Element { token, .. } = &tell.object else {
        // A follow's focus, which only its watch takes.
        return Arrival::Dropped(Refusal::Followed);
    };
    if !native(tell) {
        return Arrival::Dropped(Refusal::NotNative);
    }
    let checked = tell.checked.as_ref();
    if checked.is_some_and(|checked| last.uia_repeat(&checked.kept)) {
        return Arrival::Dropped(Refusal::Repeat);
    }
    if let Acceptance::Refused(why) = accepted() {
        return Arrival::Dropped(Refusal::Acceptance(why));
    }
    if checked.is_some_and(|checked| event::unfocused(checked.keyboard_focus.as_ref())) {
        return Arrival::Dropped(Refusal::NoKeyboardFocus);
    }
    let root = facts.map_or(RootWindow::Unknown, |facts| {
        RootWindow::Known(facts.root.handle)
    });
    match caret_target(tell, facts) {
        Ok(caret) => Arrival::Focus(QueuedFocus::Element {
            token: token.clone(),
            root,
            caret,
        }),
        Err(
            SetMismatch::Missing(_)
            | SetMismatch::Repeated(_)
            | SetMismatch::Unasked(_)
            | SetMismatch::WrongKind { .. },
        ) => Arrival::Uncached,
    }
}

/// The caret target of a UI Automation focus, judged from what its tell
/// cached and its window's class; a tell that lacks a value its kind
/// caches broke the listener's rule.
fn caret_target(tell: &Tell, facts: Option<&WindowFacts>) -> Result<CaretTarget, SetMismatch> {
    // All but the window's class, the last, which the window's facts give.
    let cached = <CaretRead as PropertySet>::PROPERTIES
        .iter()
        .filter(|id| **id != PropertyId::WindowClass)
        .map(|id| {
            let answer = tell.cached.answer(*id);
            answer.cloned().ok_or(SetMismatch::Missing(*id))
        });
    let mut reads = cached.collect::<Result<Vec<_>, _>>()?;
    let class = facts.and_then(|facts| facts.window.class.name());
    reads.push(PropertyRead {
        id: PropertyId::WindowClass,
        value: Ok(class.map(|class| PropertyValue::Text(class.to_owned()))),
    });
    let read = CaretRead::parse(PropertyReads(reads))?;
    Ok(CaretTarget::of_element(&read))
}

/// Whether the element of a UI Automation focus told as `tell` is native,
/// judged as it arrives from the tell alone, as NVDA judges it on its UI
/// Automation thread as it receives the event (`isNativeUIAElement`,
/// `UIAHandler/__init__.py` 1534 to 1541 and 1573 to 1575): its window's
/// class, else the listener's probe of that window, standing or fresh, which
/// it attached at receipt, as NVDA's check consults its cache or probes
/// (`isUIAWindow`, 1368 to 1381). One with no found window, or whose class
/// decides nothing and which carries no probe of it, is not native, as
/// NVDA's check answers "no provider" when its call fails.
// TODO(port): the Office and Internet Explorer exceptions (1550 to 1572),
// which need a read of the element at receipt that the listener's check is
// to gather into `Checked`.
fn native(tell: &Tell) -> bool {
    let Ok(Some(facts)) = &tell.window else {
        return false;
    };
    let api = by_classes(&facts.window.class, &facts.root.class).or_else(|| {
        let probe = tell.checked.as_ref()?.probe?;
        let probe = Some(probe).filter(|probe| probe.window == facts.window.handle)?;
        Some(probe.answer.backend())
    });
    api == Some(Backend::Uia)
}

/// The API a told window's class decides, `None` when it decides none or
/// the tell has no window.
pub(in crate::machinery) fn class_backend(window: Option<&WindowFacts>) -> Option<Backend> {
    window.and_then(|facts| by_classes(&facts.window.class, &facts.root.class))
}

/// A control of the line as read, before the commit names its program.
struct Unnamed {
    identity: Option<Identity>,
    window: NodeWindow,
    read: FocusRead,
    placed: Placed,
    class: ClassRead,
}

/// What a commit writes, besides its node: its entries `Unnamed` as read,
/// then `LineEntry`s once the commit has named each one's program.
struct Commit<E = LineEntry> {
    focus: E,
    /// The ancestors walked, nearest first, each with its node.
    walked: Vec<(E, Kept)>,
    /// The place in the held line of the entry the walk met.
    met: Option<usize>,
    /// Where the walk ended.
    end: WalkEnd,
    /// The places of the line the walk was given, which the commit refuses
    /// once another commit replaced that line.
    held: AsOf<Focus, Held>,
}

impl Commit<Unnamed> {
    /// Names each entry's program as its answer read it
    /// (`docs/design/protocol.md`, change 19).
    fn named(self, own: ProcessRun) -> Commit {
        let Self {
            focus,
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
            LineEntry::new(unnamed, app)
        };
        let walked = walked.into_iter();
        Commit {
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
    /// The line's outermost entry, NVDA's `ancestors[1]` with the focus
    /// its last fallback: the foreground object when the window in front
    /// cannot be read.
    outermost: (Option<Identity>, NodeWindow),
}

/// NVDA's focus difference level (`api.py` 120 to 139), as far as the
/// foreground steps need it (`docs/design/live-focus.md`, section 6.4,
/// step 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Level {
    /// 1 or less: the new focus's line shares nothing with the old below
    /// the desktop, so the foreground steps run.
    One,
    /// 2 or more.
    Deeper,
}

impl Shared {
    /// Commits the focus, `found` as a node or not, with its watch and no
    /// review position, naming each entry's program as its answer read it;
    /// detached once committed when the reader asked for its node ended.
    /// `None`, with nothing written, when the line its walk was given is no
    /// longer the one held.
    fn commit_focus(
        &mut self,
        found: NodeFound,
        commit: Commit<Unnamed>,
    ) -> Option<(Lent, Vec<UtteranceId>)> {
        let commit = commit.named(self.core.own);
        let Some(next) = self.core.focus.next(&commit) else {
            self.log(Decision::NotFocused(NotKept::Walk));
            return None;
        };
        let ended = matches!(found, NodeFound::ReaderEnded);
        let reach = match found {
            NodeFound::Node(node) => {
                self.reach(next.handle(commit.focus.identity(), node.clone()), node)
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
    fn reach(&mut self, handle: FocusHandle, node: NodeRef) -> Reach {
        let each: Each = Box::new(move |tell| {
            let event = Event::about(tell, On::Focus(handle.clone()));
            Some(events::Job::new(event).into())
        });
        let watch = self.watch(&node, FollowGroup::Base, each);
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
        detached: &AsOf<Focus, NodeWindow>,
        identity: Option<Identity>,
        node: NodeRef,
    ) {
        let Some(next) = self.core.focus.next_reattach(detached, identity.as_ref()) else {
            return;
        };
        let reach = self.reach(next.handle(identity, node.clone()), node);
        self.core.focus.reattach(next, reach);
    }

    /// Keeps a late result about the focus `of` in `slot`, or drops it.
    pub(in crate::machinery) fn keep_for(
        &mut self,
        of: &FocusCommit,
        slot: FocusSlot,
        ticket: Ticket,
    ) {
        if let Err(ticket) = self.core.focus.keep(of, slot, ticket) {
            drop(ticket);
            self.log(Decision::NotFocused(NotKept::Late(slot)));
        }
    }

    /// Writes the review position of the focus `of`, or drops it: a range
    /// for an older commit is logged, and a follow's `Unset` is not, as
    /// NVDA's `handleCaretMove` returns for an object no longer the
    /// navigator (`review.py` 165 to 176).
    fn review_to(&mut self, of: &FocusNode, review: Review) {
        match self.core.focus.review_to(of, review) {
            Ok(()) | Err(Review::Unset) => {}
            Err(Review::Text { .. }) => self.log(Decision::NotFocused(NotKept::Review)),
        }
    }
}

impl crate::Core {
    /// The commit's transition, the write `next` allowed: the focus's
    /// record, then the settings' hold, which judges the line before and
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

    /// Commits a focus no reader read, for a test or a replay: a line of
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
        let commit = fixture_commit(&self.focus, window);
        let reach = match reach {
            Some((node, watch)) => Reach::Watched {
                node,
                watch,
                review: Review::Unset,
            },
            None => Reach::Unfound,
        };
        let next = self.focus.next(&commit);
        let next = next.expect("the line it was given is the one held, in this step");
        // A fixture's commit drops no stale speech: no job's speech awaits it.
        let _expired = self.commit(next, commit, reach);
    }
}

/// A commit no reader read, of the line `focus` holds now: one entry in
/// `window`, with no identity and nothing read.
#[cfg(any(test, feature = "sim"))]
#[expect(clippy::expect_used, reason = "every property is answered")]
fn fixture_commit(focus: &Focus, window: NodeWindow) -> Commit {
    let nothing = ControlRead::PROPERTIES.iter().map(|id| PropertyRead {
        id: *id,
        value: Ok(None),
    });
    let read = ControlRead::parse(PropertyReads(nothing.collect()));
    let read = read.expect("every property answered");
    let (read, placed, class) = read.split(None);
    // Core holds no program's name, and no listener told this window's: it
    // names none.
    let app = AppName::NotRead;
    let unnamed = Unnamed {
        identity: None,
        window,
        read,
        placed,
        class,
    };
    Commit {
        focus: LineEntry::new(unnamed, app),
        walked: Vec::new(),
        met: None,
        end: WalkEnd::Top,
        held: focus.held().held,
    }
}

/// Implements the steps of a question about the focus.
macro_rules! about_focus {
    ($question:ident, $plan:ident) => {
        impl $question {
            /// Adds a step about the focus: `step` is given a subject naming
            /// its node, a new one for each step. Moving that subject into
            /// another question works against this, and no review allows it
            /// (`books/dev/src/reference/crates/verbatim-core-rewrite.md`,
            /// "The focus").
            pub fn about<S: Step>(
                &mut self,
                step: impl FnOnce(Subject<NodeRef>) -> S,
            ) -> Handle<S> {
                let subject = self.focus.subject();
                self.$plan.add(step(subject))
            }

            /// Adds a step about the focus's text, as [`about`](Self::about).
            ///
            /// # Errors
            ///
            /// The refusal a reader answers a text step of a node with no
            /// text a step reads ([`text_subject`]), and no step is added.
            pub fn about_text<S: Step>(
                &mut self,
                step: impl FnOnce(Subject<TextNodeRef>) -> S,
            ) -> Result<Handle<S>, StepFailed> {
                let subject = text_subject(self.focus.node_ref())?;
                Ok(self.$plan.add(step(subject)))
            }

            /// Adds a step acting on the focus, as [`about`](Self::about).
            ///
            /// # Errors
            ///
            /// The refusal a reader answers an act on a node with no action
            /// ([`action_subject`]), and no step is added.
            pub fn about_action<S: Step>(
                &mut self,
                step: impl FnOnce(Subject<ActionNodeRef>) -> S,
            ) -> Result<Handle<S>, StepFailed> {
                let subject = action_subject(self.focus.node_ref())?;
                Ok(self.$plan.add(step(subject)))
            }

            /// Adds a step that names something else, such as an earlier
            /// step's answer.
            pub fn add<S: Step>(&mut self, step: S) -> Handle<S> {
                self.$plan.add(step)
            }

            /// How a later step names the step of `handle`.
            ///
            /// # Errors
            ///
            /// [`NoPlace`] when `handle` names no step of this plan, which a
            /// job passes up as a defect.
            pub fn place<S>(&self, handle: &Handle<S>) -> Result<StepPlace, NoPlace> {
                self.$plan.place(handle)
            }

            /// What the step of `handle` answers, as a later step's subject.
            ///
            /// # Errors
            ///
            /// As `place`.
            pub fn earlier<S: GivesNodes>(
                &self,
                handle: &Handle<S>,
            ) -> Result<Earlier<S::Node>, NoPlace> {
                self.$plan.earlier(handle)
            }

            /// A point of what the step of `handle` answers.
            ///
            /// # Errors
            ///
            /// As `place`.
            pub fn point<S>(&self, handle: &Handle<S>, of: PointOf) -> Result<Point, NoPlace> {
                self.$plan.point(handle, of)
            }

            /// The focus it is about.
            #[must_use]
            pub const fn focus(&self) -> &FocusNode {
                &self.focus
            }
        }
    };
}

about_focus!(FocusPlan, plan);

/// The subject of a text step about `node`. Only a UI Automation element
/// has a text a step reads; an MSAA object is refused as a reader refuses
/// a text step of one, and a plain window, which has no object, as a reader
/// refuses any step that needs one.
///
/// # Errors
///
/// That refusal.
pub(crate) fn text_subject(node: &NodeRef) -> Result<Subject<TextNodeRef>, StepFailed> {
    match node {
        NodeRef::Uia(node) => Ok(Subject::<TextNodeRef>::from(node)),
        NodeRef::Msaa(_) => Err(StepFailed::Refused(StepRefusal::NoText)),
        NodeRef::Window(_) => Err(StepFailed::Refused(StepRefusal::Unsupported)),
    }
}

/// The subject of an act on `node`: a UI Automation element or an MSAA
/// object. A plain window, which has no object, is refused as a reader
/// refuses an act on one.
///
/// # Errors
///
/// That refusal.
pub(crate) fn action_subject(node: &NodeRef) -> Result<Subject<ActionNodeRef>, StepFailed> {
    match node {
        NodeRef::Uia(node) => Ok(Subject::<UiaNodeRef>::from(node).into()),
        NodeRef::Msaa(node) => Ok(Subject::<MsaaNodeRef>::from(node).into()),
        NodeRef::Window(_) => Err(StepFailed::Refused(StepRefusal::Unsupported)),
    }
}

impl FocusNode {
    /// A question about the focus.
    #[must_use]
    pub fn plan(&self) -> FocusPlan {
        FocusPlan {
            focus: self.clone(),
            plan: Plan::new(),
        }
    }
}

impl FocusPlan {
    /// The request, the focus it is about, kept for its late result, and
    /// what it is about.
    pub(in crate::machinery) fn prepare(self) -> (Thing, FocusNode, Prepared<Answers>) {
        let about = self.focus.thing();
        (about, self.focus, self.plan.prepare())
    }
}

impl KeptNode {
    /// A question about its node.
    #[must_use]
    pub fn plan(&self) -> KeptPlan {
        KeptPlan {
            node: self.node.clone(),
            plan: Plan::new(),
        }
    }
}

impl KeptPlan {
    /// Adds a step about the node: `step` is given a subject naming it, a
    /// new one for each step.
    pub fn about<S: Step>(&mut self, step: impl FnOnce(Subject<NodeRef>) -> S) -> Handle<S> {
        let subject = Subject::<NodeRef>::from(&self.node);
        self.plan.add(step(subject))
    }

    /// Adds a step about the node's text, as [`about`](Self::about).
    ///
    /// # Errors
    ///
    /// As [`FocusPlan::about_text`].
    pub fn about_text<S: Step>(
        &mut self,
        step: impl FnOnce(Subject<TextNodeRef>) -> S,
    ) -> Result<Handle<S>, StepFailed> {
        let subject = text_subject(&self.node)?;
        Ok(self.plan.add(step(subject)))
    }

    /// Adds a step that names something else, such as an earlier step's
    /// answer.
    pub fn add<S: Step>(&mut self, step: S) -> Handle<S> {
        self.plan.add(step)
    }

    /// How a later step names the step of `handle`.
    ///
    /// # Errors
    ///
    /// [`NoPlace`] when `handle` names no step of this plan.
    pub fn place<S>(&self, handle: &Handle<S>) -> Result<StepPlace, NoPlace> {
        self.plan.place(handle)
    }

    /// A point of what the step of `handle` answers.
    ///
    /// # Errors
    ///
    /// As [`place`](Self::place).
    pub fn point<S>(&self, handle: &Handle<S>, of: PointOf) -> Result<Point, NoPlace> {
        self.plan.point(handle, of)
    }

    /// What it is about, and the plan, to ask with [`Cx::ask`]: a node whose
    /// reader has ended is answered "not there", unsent.
    #[must_use]
    pub fn asked(self) -> (Thing, Plan) {
        (Thing::from(&self.node), self.plan)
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
    /// section 13.2).
    Drawn(NodeRef),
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
    /// The focus job of `tell`, a UI Automation focus the arrival queued;
    /// `None` when it names no element, which the arrival never queues.
    pub(in crate::machinery) fn parse(tell: Tell) -> Option<Self> {
        let identity = tell.identity();
        let element = match &tell.object {
            Told::Element { token, .. } if tell.kind == EventKind::UiaFocus => {
                EventElement::new(token.clone(), identity)
            }
            Told::Element { .. } | Told::Msaa(_) | Told::Followed { .. } | Told::Node(_) => {
                return None;
            }
        };
        Some(Self(Kind::Gain(Box::new(Event::about(tell, element)))))
    }

    /// Attaches a focus detached on `run` again, once `run`'s new outpost is
    /// up (`docs/design/protocol.md`, change 1).
    pub(in crate::machinery) const fn reattach(run: ProcessRun) -> Self {
        Self(Kind::Reattach(run))
    }

    /// The focus job of the object of `node`, NVDA's object queued with
    /// `gainFocus` (`IAccessibleHandler/__init__.py` 782): read with its
    /// ancestors at its turn, as `doPreGainFocus` reads them
    /// (`eventHandler.py` 386).
    pub(in crate::machinery) const fn drawn(node: NodeRef) -> Self {
        Self(Kind::Drawn(node))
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
            Kind::Gain(_) | Kind::Drawn(_) => "focus",
            Kind::Reattach(_) => "reattach",
            Kind::Initial => "initial focus",
            Kind::Fake => "fake focus",
        }
    }

    fn run(self, cx: Cx) -> Running {
        match self.0 {
            Kind::Gain(event) => Box::pin(gain_element(cx, *event)),
            Kind::Drawn(node) => Box::pin(gain_drawn(cx, node)),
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
    cx.with(true, |shared| {
        shared.reattach(&detached, found.identity, found.node);
    });
    Ok(())
}

property_set! {
    /// What an MSAA focus's window is asked when no verdict on it stands.
    struct ProviderRead, ProviderReadFields { provider: props::UiaProvider }
}

property_set! {
    /// What the live walk for `shouldAllowIAccessibleFocusEvent` reads.
    struct StatesRead, StatesReadFields { states: props::States }
}

/// The line a walk that read none commits, by its failure, one arm each
/// (`docs/design/live-focus.md`, section 6.4): the focus's own parent read
/// with no window to go on from, as NVDA's chain goes on to the desktop,
/// commits no ancestors; a due passed ends the job with nothing committed,
/// `None`; anything else is a broken rule, which ends it logged.
fn read_no_line<S, N>(failed: StepFailed) -> Result<Option<Line<S, N>>, GaveUp> {
    match failed {
        StepFailed::NotThere | StepFailed::Failed(Failure::Call(_)) => Ok(Some(Line {
            ancestors: Vec::new(),
            end: WalkEnd::Top,
            probes: Vec::new(),
        })),
        StepFailed::Failed(Failure::PastDue) => Ok(None),
        StepFailed::Failed(Failure::Defect | Failure::NoUnit) | StepFailed::Refused(_) => {
            Err(failed.into())
        }
    }
}

/// A UI Automation focus, judged as it arrived ([`judge_arrival`]).
async fn gain_element(mut cx: Cx, event: Event<EventElement>) -> Result<(), GaveUp> {
    let element = event.object();
    // Whether this job ran the committed focus's waiting watch items: once
    // at most, so a pumped item that moves the focus starts it again once.
    let mut pumped = false;
    loop {
        let held = cx.read(|core| core.focus.held());
        // The read, its walk stopping at the line held or at an MSAA window.
        let heard =
            cx.read_event::<ControlRead, EnteredRead>(element, held.until.clone(), MAX_DEPTH);
        let heard = heard.await?;
        let line = match heard.line {
            Ok(line) => line,
            Err(failed) => match read_no_line(failed)? {
                Some(line) => line,
                None => return Ok(()),
            },
        };
        let mut walked: Vec<_> = line
            .ancestors
            .into_iter()
            .map(|found| (Unnamed::of(found), Kept::Unkept))
            .collect();
        let mut end = line.end;
        // The program's focus, with the walk on through MSAA when the
        // listener's ended at an MSAA window (ADR 0003, "A UI Automation
        // focus read"); a completion that fails leaves the listener's part,
        // which meets nothing.
        let mut found = None;
        if let WalkEnd::Msaa(window) = end {
            end = WalkEnd::Top;
            let left = MAX_DEPTH.saturating_sub(u32::try_from(walked.len()).unwrap_or(MAX_DEPTH));
            let asked = completion::<ControlRead, EnteredRead>(window, held.until.clone(), left);
            match cx.ask_prepared(Thing::from(&event), asked).await {
                Ok(completed) => {
                    if let Ok(line) = completed.line {
                        let ancestors = line.ancestors.into_iter();
                        walked.extend(ancestors.map(|found| {
                            let node = Kept::Node(found.node.clone());
                            (Unnamed::of(found), node)
                        }));
                        end = line.end;
                    }
                    let focus = completed.focus.map(|found| (found.identity, found.node));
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
            let asked = cx.ask_prepared(Thing::from(&event), focus_of::<()>());
            let found = asked.await;
            found.map(|found| (found.identity, found.node))
        };
        let node = match found {
            Ok((identity, node)) => match (&identity, &heard.element.identity) {
                (Some(focused), Some(read)) if focused.is(read) => NodeFound::Node(node),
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

/// Which of `processFocusNVDAEvent`'s tests a candidate takes: an MSAA
/// focus's, or none, as a foreground and a menu start queue with neither
/// (`IAccessibleHandler/__init__.py` 762 to 783, 893, 973).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(in crate::machinery) enum Tests {
    Focus,
    Forced,
    /// A menu start's: its object must be a menu (`processMenuStartWinEvent`,
    /// 963 to 965).
    MenuStart,
}

/// What became of a candidate the drain tried.
#[derive(Debug)]
pub(super) enum Candidate {
    /// Valid, and to be queued as the focus: its node alone, its ancestors
    /// read at its job's turn.
    Valid(NodeRef, QueuedFocus),
    /// Valid, the last queued focus again: nothing is queued.
    Repeat,
    /// Not valid, so.
    Refused(Refusal),
}

/// Tries the MSAA object `ids` names as the focus, in its window `window`
/// that `about` asks in, by NVDA's calls (`processFocusWinEvent` from 736,
/// `processFocusNVDAEvent` 762 to 783): the object made only outside a UI
/// Automation window (`winEventToNVDAEvent` 576 to 582), the list redirect
/// for a focus's, the repeat of the last queued focus and
/// `shouldAllowIAccessibleFocusEvent`, as `tests` says. Only what those
/// judgements read is read, the object with no walk, so the last queued
/// focus is written as soon as the object is identified (section 13.2 of
/// `docs/design/live-focus.md`). Each read is a machinery read, kept out of
/// the running job's reads.
pub(in crate::machinery) async fn candidate(
    cx: &mut Cx,
    (ids, window, about): (MsaaIds, Option<&WindowFacts>, Thing),
    tests: Tests,
    redirect: Redirect,
) -> Candidate {
    match window_api(cx, &about, (ids.window, window)).await {
        Ok(Backend::Uia) => return Candidate::Refused(Refusal::UiaWindow),
        Ok(Backend::Msaa) => {}
        Err(why) => return Candidate::Refused(Refusal::Unread(why)),
    }
    let asked = of_msaa_event::<CandidateRead>(ids, redirect);
    let object = match cx.ask_prepared(about, asked).await {
        Ok(object) => object,
        Err(why) => return Candidate::Refused(Refusal::Unread(why)),
    };
    if tests == Tests::Focus {
        match unforced(cx, &object).await {
            Ok(()) => {}
            Err(Unforced::Repeat) => return Candidate::Repeat,
            Err(Unforced::NotFocused) => return Candidate::Refused(Refusal::NotFocused),
        }
    }
    let role = object.read.role().or_empty().copied();
    if tests == Tests::MenuStart && role != Some(Role::Menu) {
        return Candidate::Refused(Refusal::NotMenu);
    }
    let root = RootWindow::Known(window.map_or(object.window.top_level, |facts| facts.root.handle));
    let queued = QueuedFocus::Object {
        identity: object.identity.clone(),
        root,
        role,
        caret: CaretTarget::Takes,
    };
    Candidate::Valid(object.node, queued)
}

/// Why an MSAA focus queued with no force is not queued.
pub(in crate::machinery) enum Unforced {
    /// It repeats the last queued focus.
    Repeat,
    /// Neither it nor an ancestor is focused.
    NotFocused,
}

/// NVDA's tests of an MSAA focus queued with no force
/// (`processFocusNVDAEvent`, `IAccessibleHandler/__init__.py` 767 to 772):
/// the repeat of the last queued focus, then
/// `shouldAllowIAccessibleFocusEvent` (`NVDAObjects/IAccessible/__init__.py`
/// 874 to 892): the object's own states, then, when it is not focused, its
/// ancestors' read live to the first focused one; a walk that failed finds
/// none, as NVDA's loop ends with no focused object.
pub(in crate::machinery) async fn unforced(
    cx: &mut Cx,
    object: &Found<CandidateRead>,
) -> Result<(), Unforced> {
    let identity = object.identity.as_ref();
    if cx.with(false, |shared| {
        shared.core.queue.last_focus.repeated_by(identity)
    }) {
        return Err(Unforced::Repeat);
    }
    let focused = object
        .read
        .states()
        .or_empty()
        .is_some_and(|states| states.contains(State::Focused));
    // A walk that gave up shows no focused ancestor.
    let allowed = focused
        || focused_above(cx, &object.node)
            .await
            .is_ok_and(|above| above);
    if allowed {
        Ok(())
    } else {
        Err(Unforced::NotFocused)
    }
}

/// The API that reads `handle`, whose facts are `window`, as NVDA's
/// `isUIAWindow` judges it (`IAccessibleHandler/__init__.py` 577): by its
/// class, else by the verdict standing, else by its probe, asked of the
/// program `about` names.
pub(in crate::machinery) async fn window_api(
    cx: &mut Cx,
    about: &Thing,
    (handle, window): (verbatim_model::WindowHandle, Option<&WindowFacts>),
) -> Result<Backend, NotRead> {
    let api =
        class_backend(window).or_else(|| cx.with(false, |shared| shared.core.verdict_on(handle)));
    if let Some(api) = api {
        return Ok(api);
    }
    // The probe is the window's own fact, read by its handle with no MSAA
    // object, as NVDA's `isUIAWindow` reads it. The outpost answers it for
    // every window and fails the read of one gone: an answer without it is
    // malformed. A probe that timed out answers "no provider", as NVDA's
    // cancelled check does (`docs/parity/backends.md`, "The UIA provider
    // probe").
    let subject = Subject::<MsaaNodeRef>::window(handle);
    let read = cx
        .ask(about.clone(), ReadStep::<ProviderRead>::of(subject))
        .await?;
    let Ok(Some(&probe)) = read.provider() else {
        return Err(NotRead::Unanswered(Unanswered::Malformed));
    };
    // The reducer wrote it as the answer arrived; the caller is judged by
    // its own probe, as NVDA's check answers its own.
    Ok(probe.answer.backend())
}

/// The focus job of an object a path drew, NVDA's `gainFocus` on it: read
/// with its ancestors and committed at its turn, under ADR 0003's narrow
/// ordering rule.
async fn gain_drawn(mut cx: Cx, node: NodeRef) -> Result<(), GaveUp> {
    read_and_commit(&mut cx, node, NarrowRule::Kept).await
}

/// Whether an ancestor of `node` is focused, its states read live up to the
/// top, as `shouldAllowIAccessibleFocusEvent` walks its parents.
async fn focused_above(cx: &mut Cx, node: &NodeRef) -> Result<bool, GaveUp> {
    let walk = Ancestors::<StatesRead> {
        subject: Subject::from(node),
        until: Vec::new(),
        depth: MAX_DEPTH,
        include_subject: false,
        set: PhantomData,
    };
    let line = cx.ask(node, walk).await?;
    let mut ancestors = line.ancestors.iter();
    Ok(ancestors.any(|found| {
        found
            .read
            .states()
            .or_empty()
            .is_some_and(|states| states.contains(State::Focused))
    }))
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

/// Whether a commit ran, or was refused since the line its walk was given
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
    let committed = cx.with(true, |shared| shared.commit_focus(found, commit));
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

/// NVDA's `doPreGainFocus` at a difference level of 1 or less
/// (`eventHandler.py` 395 to 413): the object in front read live,
/// `objectInForeground`, else `outermost`, the line's entry below the
/// desktop or the focus; written as the foreground object; then
/// `event_foreground`'s `cancelSpeech` (`NVDAObjects/__init__.py` 1382 to
/// 1388; `docs/design/live-focus.md`, section 6.4).
async fn foreground_steps(cx: &mut Cx, outermost: (Option<Identity>, NodeWindow)) {
    let (identity, window) = match object_in_foreground(cx).await {
        Some(found) => (found.identity, found.window),
        None => outermost,
    };
    cx.change(move |core| core.foreground.set(identity, window));
    cx.stop_all_speech();
}

/// NVDA's `objectInForeground` (`NVDAObjects/__init__.py` 368 to 378): the
/// foreground window's object, through the API NVDA picks for it, or read
/// plain for the desktop window, a ghost or a hung window, as
/// `kwargsFromSuper` makes them (`NVDAObjects/window/__init__.py` 84 to 98).
/// `None` when it could not be read, which is logged.
async fn object_in_foreground(cx: &mut Cx) -> Option<Found<()>> {
    let front = cx
        .blocking(Shell::focus_window(StartWindow::Foreground))
        .await;
    let (about, subject) = match front {
        Ok(FocusWindowRead::Program { facts, program }) => {
            let handle = facts.window.handle;
            let window = Ok(Some(facts.clone()));
            let about = Thing::in_window(&window, program);
            match window_api(cx, &about, (handle, Some(facts.as_ref()))).await {
                Ok(backend) => {
                    let subject: Subject<NodeRef> = match backend {
                        Backend::Uia => Subject::<UiaNodeRef>::window(handle).into(),
                        Backend::Msaa => Subject::<MsaaNodeRef>::window(handle).into(),
                    };
                    (about, subject)
                }
                Err(why) => {
                    cx.with(false, |shared| {
                        shared.log(Decision::NoForeground(NoObject::Unread(why)));
                    });
                    return None;
                }
            }
        }
        Ok(
            FocusWindowRead::Desktop(window)
            | FocusWindowRead::Ghost {
                window,
                stands_for: _,
            }
            | FocusWindowRead::Hung(window),
        ) => (
            Thing::plain(),
            Subject::<WindowNodeRef>::plain(window).into(),
        ),
        Ok(FocusWindowRead::Gone) => {
            cx.with(false, |shared| {
                shared.log(Decision::NoForeground(NoObject::Gone));
            });
            return None;
        }
        Ok(FocusWindowRead::ConsoleHostUnread(_)) => {
            cx.with(false, |shared| {
                shared.log(Decision::NoForeground(NoObject::ConsoleHostUnread));
            });
            return None;
        }
        Err(failed) => {
            cx.with(false, |shared| {
                shared.log(Decision::NoForeground(NoObject::Failed(failed)));
            });
            return None;
        }
    };
    match cx.ask(about, ReadStep::<()>::of(subject).with_node()).await {
        Ok(found) => Some(found),
        Err(why) => {
            cx.with(false, |shared| {
                shared.log(Decision::NoForeground(NoObject::Unread(why)));
            });
            None
        }
    }
}

impl Cx {
    /// Writes `review` as the review position of the committed focus, if
    /// `focus` is still its node; otherwise drops it, logging a range as
    /// written for a focus no longer committed.
    pub fn review_to(&mut self, focus: &FocusNode, review: Review) {
        let of = focus.clone();
        self.with(true, |shared| shared.review_to(&of, review));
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

/// Whether a commit of a node runs ADR 0003's narrow ordering rule, the
/// committed focus's watch pumped when the walk met it: a drawn focus keeps
/// it; [`Cx::focus_now`], NVDA's `executeEvent`, skips it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum NarrowRule {
    Kept,
    Skipped,
}

/// Reads `node` and its ancestors up to the line held, and commits it, as
/// NVDA's `doPreGainFocus` reads the focus's ancestors as the event runs
/// (`eventHandler.py` 386, `api.py` 80 to 150): read again when another
/// commit replaced that line during the read or the watch's pump.
async fn read_and_commit(cx: &mut Cx, node: NodeRef, narrow: NarrowRule) -> Result<(), GaveUp> {
    // Whether this commit tried ran the committed focus's waiting watch
    // items: once per commit tried, as in `gain_element`.
    let mut pumped = false;
    loop {
        let held = cx.read(|core| core.focus.held());
        let mut plan = Plan::new();
        let read = plan.add(ReadStep::<ControlRead>::of(Subject::from(&node)).with_node());
        let line = plan.add(Ancestors::<EnteredRead> {
            subject: Subject::from(&node),
            until: held.until,
            depth: MAX_DEPTH,
            include_subject: false,
            set: PhantomData,
        });
        let mut got = cx.ask(&node, plan).await?;
        let found = got.get(read)?;
        let line = match got.get(line) {
            Ok(line) => line,
            Err(failed) => match read_no_line(failed)? {
                Some(line) => line,
                None => return Ok(()),
            },
        };
        let met = held.held.met(line.end)?;
        if narrow == NarrowRule::Kept
            && !pumped
            && met == Some(0)
            && let Some(mark) = cx.read(pumped_watch)
        {
            pumped = true;
            cx.run_watch_pending(mark.pump()).await;
            if !cx.still(&mark) {
                continue;
            }
        }
        let end = line.end;
        let walked = line.ancestors.into_iter().map(|found| {
            let node = Kept::Node(found.node.clone());
            (Unnamed::of(found), node)
        });
        let mut commit = Commit {
            focus: Unnamed::of(found),
            walked: walked.collect(),
            met,
            end,
            held: held.held,
        };
        read_dialogs(cx, &mut commit, Some(&node)).await?;
        if commit_and_run(cx, NodeFound::Node(node.clone()), commit).await == Ran::Stale {
            // Another focus was committed: its watch is not the one pumped.
            pumped = false;
            continue;
        }
        return Ok(());
    }
}

/// Reads the text of each dialog `commit` brings into the line with no
/// description of its own, the focus or a walked ancestor, NVDA's
/// `Dialog._get_description` (`NVDAObjects/behaviors.py` 184 to 189), in one
/// ask while the job holds the line's nodes, and writes it as its
/// description (`docs/design/live-focus.md`, section 13.5). The focus's
/// node is `focus`, when found. A dialog whose walk fails, or whose reader
/// ended, is said without its text.
async fn read_dialogs(
    cx: &mut Cx,
    commit: &mut Commit<Unnamed>,
    focus: Option<&NodeRef>,
) -> Result<(), GaveUp> {
    let rules = Rules::loaded();
    let wants = |unnamed: &Unnamed| {
        let own = unnamed.read.description().or_empty().cloned();
        behaviours::of(&unnamed.class, &rules).has(Is::Dialog)
            && own.is_none_or(|own| own.trim().is_empty())
    };
    let mut entries: Vec<(&mut Unnamed, Option<&NodeRef>)> = Vec::new();
    if wants(&commit.focus) {
        entries.push((&mut commit.focus, focus));
    }
    for (unnamed, kept) in &mut commit.walked {
        if wants(unnamed) {
            let node = match kept {
                Kept::Node(node) => Some(&*node),
                Kept::Unkept => None,
            };
            entries.push((unnamed, node));
        }
    }
    let Some((first, _)) = entries.first() else {
        return Ok(());
    };
    // A line's walk ends at a process boundary, so every entry is served
    // by the focus's program.
    let about = Thing::from(&first.window);
    let mut plan = Plan::new();
    let mut steps = Vec::new();
    for (unnamed, node) in &entries {
        // A node of the outpost, else the MSAA object by its ids, else a
        // UI Automation element the listener read, by its window, which is
        // the dialog only when the window's element is: its identity is
        // checked below.
        let (subject, include_subject) =
            match (node, unnamed.identity.as_ref().and_then(Identity::msaa_ids)) {
                (Some(node), _) => (Subject::<NodeRef>::from(*node), false),
                (None, Some(ids)) => (
                    Subject::<MsaaNodeRef>::event(ids, Redirect::No).into(),
                    false,
                ),
                (None, None) => (
                    Subject::<UiaNodeRef>::window(unnamed.window.handle).into(),
                    true,
                ),
            };
        steps.push((
            plan.add(dialog::walk(subject, include_subject)),
            include_subject,
        ));
    }
    let mut got = match cx.ask(about, plan).await {
        Ok(got) => got,
        Err(why @ (Unanswered::NotResponding | Unanswered::Left)) => return Err(why.into()),
        Err(why @ (Unanswered::NotThere | Unanswered::ReaderEnded | Unanswered::Malformed)) => {
            cx.log(Decision::NoDialogText(NoDialogText::Unread(
                NotRead::Unanswered(why),
            )));
            return Ok(());
        }
    };
    for ((unnamed, _), (step, include_subject)) in entries.into_iter().zip(steps) {
        let tree = match got.get(step) {
            Ok(tree) => tree,
            Err(failed) => {
                cx.log(Decision::NoDialogText(NoDialogText::Unread(NotRead::Step(
                    failed,
                ))));
                continue;
            }
        };
        if include_subject {
            let walked = tree
                .nodes
                .first()
                .and_then(|root| root.node.identity.as_ref());
            let same = match (walked, unnamed.identity.as_ref()) {
                (Some(walked), Some(dialog)) => walked.is(dialog),
                (None | Some(_), None) | (None, Some(_)) => false,
            };
            if !same {
                cx.log(Decision::NoDialogText(NoDialogText::NotTheWindows));
                continue;
            }
        }
        let Some(text) = dialog::text(&tree, include_subject).filter(|text| !text.is_empty())
        else {
            continue;
        };
        unnamed.read = unnamed.read.described(text);
    }
    Ok(())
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
