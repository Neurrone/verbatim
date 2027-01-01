//! The focus: the job a UI Automation or MSAA focus becomes, which judges,
//! reads, commits and then runs the `FocusEntered` and `GainFocus` lists, as
//! NVDA's `executeEvent` and `api.setFocusObject` do (`eventHandler.py` 312
//! to 429, `api.py` 80 to 194), and the reattach job. What a commit writes is
//! in `commit`, and the lists it then runs in `gaining`.
//!
//! Beside it stand the last queued focus, NVDA's foreground object, the desktop
//! switch, and the rounds of reads that the rules on a focus ask for. The rules
//! themselves are `settings_apps_and_rules::rules`, and whether an event's
//! window counts is `commands_and_events::acceptance`.
//!
//! The focus's record and its kept facts are its record module's, which
//! holds no job. Features never read, find, watch or keep a focus; their
//! handlers are lent it as an [`On::Focus`], judge a kept one only through
//! `Cx::is` and `Cx::still`, and keep a late result about it only through
//! `UnkeptFocus::keep_for`.

mod candidate;
mod cells;
mod commit;
pub(crate) mod desktop;
mod finding;
pub(crate) mod foreground_object;
mod foreground_reading;
mod gaining;
mod instance;
pub(crate) mod last_queued_focus;
mod reading;
mod record;
pub(crate) mod rule_rounds;
mod rules_request;
pub(crate) mod still_current;
mod subject;
mod text;
mod with_focus;

pub(in crate::machinery) use with_focus::queue_object_with_focus;

use std::convert::Infallible;
use std::sync::Arc;

use verbatim_model::{Backend, Phrase, WindowHandle};
use verbatim_protocol::peer::UiaFocusTell;
use verbatim_protocol::peer::batch::Redirect;
use verbatim_protocol::peer::plan::{Completed, completion, focus_of, of_msaa_event};
use verbatim_protocol::peer::step::Found;
use verbatim_protocol::peer::walk::Steps;
use verbatim_protocol::peer::walk_answers::{CrossingWalkEnd, HeardWalkEnd};
use verbatim_protocol::peer::{AppFailure, NoAnswer, NotRead, StepFailed, Unanswered};
use verbatim_protocol::peer::{CoreRef, EventKind, ProcessKey, ProcessRun, Token};
use verbatim_protocol::peer::{MsaaNodeRef, NodeRef, NodeWindow};

#[cfg(test)]
pub(crate) use record::EntryFields;

use super::settings_apps_and_rules::rules::Generation;
pub use record::{AncestorNode, Focus, FocusCommit, FocusHandle, FocusNode, Review};
pub(crate) use record::{AncestryEntry, LastSelection, Place};
use record::{Kept, MOST_ANCESTORS};

use super::commands_and_events::event::{Event, EventElement};
use super::commands_and_events::events::{Ended, Refocused};
use super::control::{KeptNode, NodePlan};
use super::cx::Cx;
use super::jobs::failure::GaveUp;
use super::jobs::queue::{Entry, Running};
use super::jobs::tickets::Awaited;
use super::object::UnruledControl;
use super::processes::question_subject::{KeptElement, Thing, window_of};
use super::reducer::Decision;
use super::reducer::started::{About, place_of_node};
use crate::core::Core;
use crate::features::{self, CandidateRead, EnteredRead, FocusedRead};
use last_queued_focus::{FoundBy, MayRepeat, Started};
use still_current::AsOf;
use verbatim_control_protocol::JobPlace;

pub(super) use candidate::Candidate;
pub(in crate::machinery) use candidate::{
    Again, MsaaFocus, Tests, Unforced, candidate, parents_of, window_api,
};
use commit::Commit;
pub(in crate::machinery) use commit::NewFocus;
pub use finding::CaretFocus;
use finding::NodeFound;
use gaining::{Ran, commit_and_run};
pub(in crate::machinery) use instance::Instance;
pub(crate) use instance::WhichControl;
use reading::{Pumped, Redirected, ToCommit, pump, read_and_commit, read_no_ancestry};
pub(in crate::machinery) use subject::MenuItem;
pub(crate) use subject::Subject;
pub(crate) use text::FocusText;

/// The focus jobs: what a UI Automation focus becomes, what the drain
/// chose of the MSAA focuses and foregrounds, and a detached focus attached
/// again at its program's new outpost.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct Job(Kind);

#[derive(Debug, serde::Serialize, serde::Deserialize)]
enum Kind {
    Gain(Instance, Box<Event<EventElement>>),
    /// The object of a foreground or a menu start, queued as NVDA queues `gainFocus`
    /// on an object it built: its node, read with its ancestors at the job's turn.
    Started(
        Instance,
        #[serde(with = "crate::machinery::saved::held")] MsaaNodeRef,
        Started,
    ),
    /// The same of the object with the focus, which no event named.
    WithFocus(
        Instance,
        #[serde(with = "crate::machinery::saved::held")] NodeRef,
    ),
    /// The same of an MSAA focus, with how it was found and the focus it may repeat.
    MsaaFocus(
        Instance,
        #[serde(with = "crate::machinery::saved::held")] MsaaNodeRef,
        FoundBy,
        MayRepeat,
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
    /// A listener that replaced another is registered, and an event may have been
    /// missed meanwhile.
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

    /// Whether an event told it, rather than Core finding it.
    pub(in crate::machinery) const fn is_told(&self) -> bool {
        match &self.0 {
            Kind::Gain(..)
            | Kind::Started(..)
            | Kind::MsaaFocus(_, _, FoundBy::Event | FoundBy::InPlace(_), _) => true,
            Kind::MsaaFocus(_, _, FoundBy::AfterMenu, _)
            | Kind::WithFocus(..)
            | Kind::Searched(_)
            | Kind::Reattach(_)
            | Kind::Initial
            | Kind::Fake
            | Kind::Retake(_) => false,
        }
    }

    /// The window of the focus or foreground event that told it, where one did
    /// and named one.
    pub(in crate::machinery) fn told_in(&self) -> Option<NodeWindow> {
        match &self.0 {
            Kind::Gain(_, event) => window_of(event.window(), event.program()),
            Kind::MsaaFocus(_, node, FoundBy::Event | FoundBy::InPlace(_), _)
            | Kind::Started(_, node, Started::Foreground) => node.object().window().cloned(),
            Kind::MsaaFocus(_, _, FoundBy::AfterMenu, _)
            | Kind::Started(_, _, Started::Menu(_))
            | Kind::WithFocus(..)
            | Kind::Searched(_)
            | Kind::Reattach(_)
            | Kind::Initial
            | Kind::Fake
            | Kind::Retake(_) => None,
        }
    }

    /// Attaches a focus detached on `run` again, once `run`'s new outpost is
    /// up.
    pub(in crate::machinery) const fn reattach(run: ProcessRun) -> Self {
        Self(Kind::Reattach(run))
    }

    /// The focus job of the object `node` of the event `by`, NVDA's object queued with
    /// `gainFocus` (`IAccessibleHandler/__init__.py` 782): read with its
    /// ancestors at its turn, as `doPreGainFocus` reads them
    /// (`eventHandler.py` 386). `instance` is what it is queued as.
    pub(in crate::machinery) const fn started(
        instance: Instance,
        node: MsaaNodeRef,
        by: Started,
    ) -> Self {
        Self(Kind::Started(instance, node, by))
    }

    /// The same of the object with the focus, `node`.
    pub(in crate::machinery) const fn with_focus(instance: Instance, node: NodeRef) -> Self {
        Self(Kind::WithFocus(instance, node))
    }

    /// The same of the MSAA focus `node`, found as `from`, with `may_repeat` the focus
    /// that it may repeat.
    pub(in crate::machinery) fn msaa_focus(
        instance: Instance,
        (node, from): (MsaaNodeRef, FoundBy),
        may_repeat: MayRepeat,
    ) -> Self {
        Self(Kind::MsaaFocus(instance, node, from, may_repeat))
    }

    /// NVDA's `_setInitialFocus` (`core.py` 422 to 435), which the reducer
    /// queues once as it starts, and which queues itself again behind a focus
    /// that waits. It is also what finds a focus that came before the first listener's
    /// registration.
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
            Kind::Gain(..) | Kind::Started(..) | Kind::WithFocus(..) | Kind::MsaaFocus(..) => {
                "focus"
            }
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
            Kind::Started(_, node, by) => About {
                event: Some(by.event()),
                place: place_of_node(&node.clone().into()),
            },
            Kind::WithFocus(_, node) => About::place(place_of_node(node)),
            Kind::MsaaFocus(_, node, from, _) => About {
                event: match from {
                    FoundBy::Event | FoundBy::InPlace(_) => Some(EventKind::MsaaFocus),
                    FoundBy::AfterMenu => None,
                },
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
            Kind::Started(instance, node, by) => Box::pin(async move {
                let focus = ToCommit::Started(node, by);
                let gained = read_and_commit(&mut cx, (instance, focus), MayRepeat::Nothing).await;
                or_gave_up(&mut cx, instance, gained)
            }),
            Kind::WithFocus(instance, node) => Box::pin(async move {
                let focus = ToCommit::Focus(node);
                let gained = read_and_commit(&mut cx, (instance, focus), MayRepeat::Nothing).await;
                or_gave_up(&mut cx, instance, gained)
            }),
            Kind::MsaaFocus(instance, node, from, may_repeat) => Box::pin(async move {
                let focus = match from {
                    FoundBy::Event | FoundBy::AfterMenu => ToCommit::Focus(node.into()),
                    FoundBy::InPlace(swapped) => ToCommit::InPlace(node, swapped),
                };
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
/// outpost reports the same element focused, itself or as the control that a rule gives
/// the focus to: only its node is found again,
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
    let about = Thing::from(window);
    let found = match api {
        Backend::Uia => cx.ask_prepared(about, focus_of::<CandidateRead>()).await,
        Backend::Msaa => {
            let client = with_focus::client(window.handle);
            let asked = of_msaa_event::<CandidateRead>(client, Redirect::FocusChain);
            cx.ask_prepared(about, asked).await.map(Found::from)
        }
    };
    let Ok(found) = found else {
        return Ok(());
    };
    let rules = with_focus::in_force(&cx);
    let with_focus::Compared::Same(node) =
        with_focus::compared(&mut cx, &rules, (None, &found)).await?
    else {
        return Ok(());
    };
    cx.with_turn(true, |shared, turn| {
        let trace = turn.borrow().trace();
        shared.reattach(trace, &detached, node);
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
        // The read, its walk stopping at the ancestry held or at a window that
        // the listener does not read.
        let heard =
            cx.read_focus_event::<FocusedRead, EnteredRead>(element, held.stop(MOST_ANCESTORS));
        let heard = heard.await?;
        if let Some(why) = heard.element.read.unmade() {
            return Err(why.into());
        }
        let (nodes, ended) = match heard.ancestors {
            Ok(ancestry) => (ancestry.nodes, ancestry.end),
            Err(failed) => match read_no_ancestry(failed)? {
                Some(none) => (none.nodes, HeardWalkEnd::Ended(none.end)),
                None => return Ok(()),
            },
        };
        let mut walked: Vec<_> = nodes
            .into_iter()
            .map(|found| (UnruledControl::of(found, cx), Kept::Unkept))
            .collect();
        // The program's focus, with the walk on from a window that the
        // listener's stopped at (ADR 0003, "A UI Automation focus read").
        let (end, found) = match ended {
            HeardWalkEnd::Ended(end) => (end, None),
            HeardWalkEnd::StoppedAt { window, api } => {
                match left_of(MOST_ANCESTORS, walked.len()) {
                    Some(left) => {
                        let asked = completion::<(), EnteredRead>(window, api, held.stop(left));
                        let completed = cx.ask_prepared(Thing::from(&event), asked).await;
                        completed_walk(cx, &mut walked, window, completed)?
                    }
                    None => (CrossingWalkEnd::Most, None),
                }
            }
        };
        let met = held.held.met(end)?;
        // A focus inside the committed one comes after that focus's waiting changes,
        // which another process told.
        if pump(cx, met, &mut pumped).await == Pumped::Replaced {
            continue;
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
            focus: NewFocus::sought_apart(UnruledControl::of(heard.element, cx), node),
            walked,
            met,
            end,
            held: held.held,
        };
        let focused = Redirected::of(cx, commit).await?;
        // The control it went to may be inside where the reporter was not.
        if focused.pump(cx, &mut pumped).await == Pumped::Replaced {
            continue;
        }
        if commit_and_run(cx, focused).await? == Ran::Stale {
            // Another focus was committed: its watch is not the one pumped.
            pumped = false;
            continue;
        }
        return Ok(());
    }
}

/// The end of a walk that the listener stopped at `window`, once the program's outpost
/// answered `completed`, whose ancestors join `walked`; with it the program's focus, or
/// why it has none, `None` where the request read nothing of it.
///
/// Where the walk on from the window failed, the listener's part stands, which goes no
/// higher and meets nothing. The parent it lacks is that window, so an end above it, as
/// the desktop, would take a focus inside the same window for a change of window.
fn completed_walk(
    cx: &mut Cx,
    walked: &mut Vec<(UnruledControl, Kept)>,
    window: WindowHandle,
    completed: Result<Completed<(), EnteredRead>, Unanswered>,
) -> Result<(CrossingWalkEnd, Option<finding::ProgramFocus>), GaveUp> {
    let lacks_parent = CrossingWalkEnd::ParentFailed {
        why: NoAnswer::Failed(AppFailure::Unreadable),
        from: Some(window),
    };
    Ok(match completed {
        Ok(completed) => {
            let end = match completed.ancestors {
                Ok(ancestry) => {
                    walked.extend(ancestry.nodes.into_iter().map(|found| {
                        let node = Kept::Node(found.node.clone());
                        (UnruledControl::of(found, cx), node)
                    }));
                    ancestry.end
                }
                Err(StepFailed::NotThere | StepFailed::Failed(_) | StepFailed::Refused(_)) => {
                    lacks_parent
                }
            };
            let focus = completed
                .focus
                .map(|found| (found.identity, found.node, found.read));
            (end, Some(focus.map_err(NotRead::Step)))
        }
        Err(why @ Unanswered::Left) => return Err(why.into()),
        Err(why @ Unanswered::NotResponding) => (lacks_parent, Some(Err(NotRead::Unanswered(why)))),
        Err(Unanswered::NotThere | Unanswered::ReaderEnded | Unanswered::Malformed) => {
            (lacks_parent, None)
        }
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
        let executed =
            read_and_commit(self, (instance, ToCommit::Now(node)), MayRepeat::Nothing).await;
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
