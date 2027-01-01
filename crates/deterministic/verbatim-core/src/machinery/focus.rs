//! The focus: the job a UI Automation or MSAA focus becomes, which judges,
//! reads, commits and then runs the `FocusEntered` and `GainFocus` lists, as
//! NVDA's `executeEvent` and `api.setFocusObject` do (`eventHandler.py` 312
//! to 429, `api.py` 80 to 194), and the reattach job. What a commit writes is
//! in `commit`, and the lists it then runs in `gaining`; `proposal` takes a focus from its
//! join to its one ending.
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
mod proposal;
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

use verbatim_model::{Backend, Phrase};
use verbatim_protocol::peer::batch::Redirect;
use verbatim_protocol::peer::plan::{focus_of, of_msaa_event};
use verbatim_protocol::peer::step::Found;
use verbatim_protocol::peer::{NodeRef, NodeWindow, ProcessKey, ProcessRun};

#[cfg(test)]
pub(crate) use record::EntryFields;

pub use record::{AncestorNode, Focus, FocusCommit, FocusHandle, FocusNode, FocusView};
pub(crate) use record::{LastSelection, Place};

use super::commands_and_events::event::EventElement;
use super::commands_and_events::events::{Ended, Refocused};
use super::control::{KeptNode, NodePlan};
use super::cx::Cx;
use super::jobs::failure::GaveUp;
use super::jobs::queue::{Entry, Running};
use super::jobs::tickets::Awaited;
use super::navigator::Review;
use super::processes::question_subject::{KeptElement, Thing};
use super::reducer::Decision;
use super::reducer::started::About;
use crate::core::Core;
use crate::features::{self, CandidateRead};
use still_current::AsOf;
use verbatim_control_protocol::JobPlace;

pub(super) use candidate::Candidate;
pub(in crate::machinery) use candidate::{
    Again, MsaaFocus, Tests, Unforced, candidate, parents_of, window_api,
};
#[cfg(test)]
pub(in crate::machinery) use commit::fixture_control;
pub(in crate::machinery) use commit::{Committed, NewFocus};
pub use finding::CaretFocus;
pub(in crate::machinery) use instance::Instance;
pub(crate) use instance::{WhichControl, WhichFocus};
use proposal::{Proposal, Settled};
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
    /// A focus that joined.
    Proposed(Proposal),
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
    /// Whether an event told it, rather than Core finding it.
    pub(in crate::machinery) const fn is_told(&self) -> bool {
        match &self.0 {
            Kind::Proposed(proposal) => proposal.is_told(),
            Kind::Searched(_)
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
            Kind::Proposed(proposal) => proposal.told_in(),
            Kind::Searched(_)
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

impl From<Proposal> for Job {
    fn from(proposal: Proposal) -> Self {
        Self(Kind::Proposed(proposal))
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
            Kind::Proposed(_) => "focus",
            Kind::Searched(_) => "focus search",
            Kind::Reattach(_) => "reattach",
            Kind::Initial => "initial focus",
            Kind::Fake => "fake focus",
            Kind::Retake(_) => "focus retake",
        }
    }

    fn about(&self) -> About {
        match &self.0 {
            Kind::Proposed(proposal) => proposal.about(),
            Kind::Reattach(run) => About::place(JobPlace::Program(ProcessKey::Run(*run))),
            Kind::Searched(searched) => About::place(searched.place()),
            // Each finds the focus at its turn.
            Kind::Initial | Kind::Fake | Kind::Retake(_) => About::NOTHING,
        }
    }

    fn run(self, cx: Cx) -> Running {
        match self.0 {
            Kind::Proposed(proposal) => Box::pin(proposal.run(cx)),
            Kind::Searched(searched) => Box::pin(searched.run(cx)),
            Kind::Reattach(run) => Box::pin(reattach(cx, run)),
            Kind::Initial => Box::pin(with_focus::initial(cx)),
            Kind::Fake => Box::pin(with_focus::fake(cx)),
            Kind::Retake(after) => Box::pin(with_focus::retake(cx, after)),
        }
    }
}

/// A focus detached on `run` becomes live again, silently, when `run`'s new
/// outpost reports the same element focused, itself or as the control that a rule gives
/// the focus to: only its node is found again,
/// under a new commit's number, so that nothing held across a wait writes
/// into it. The element is asked for by the API that the focus was read by, since
/// UI Automation's identity of an MSAA focus's window is not the object's.
/// Nothing is spoken, announced or told to the profiles.
async fn reattach(mut cx: Cx, run: ProcessRun) -> Result<(), GaveUp> {
    let detached = cx.read_for(|core, run| core.focus().detached_on(*run), run);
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

/// The committed focus's watch, kept by the focus job across its pump and
/// judged after it by `still`, ADR 0003's narrow ordering rule, which has no
/// NVDA counterpart.
fn pumped_watch(core: &Core) -> Option<AsOf<Focus, WatchPump>> {
    core.focus().watch_mark()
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
    /// Writes `review` as the review position, if the navigator is on `focus`, committed
    /// still; otherwise drops it, logging a range as written for a focus no longer
    /// committed.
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
        let executed = Proposal::execute(self, node).await;
        self.leave();
        let (Settled::Committed(committed) | Settled::Unsaid(committed)) = executed?;
        self.log(Decision::Refocused(self.running()));
        Err(Ended::Refocused(Refocused::of(committed)))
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
