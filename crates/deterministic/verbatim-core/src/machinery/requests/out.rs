//! A request made: who awaits it, what it is about and until when, before its
//! reader is up and after.

use std::fmt;
use std::sync::Arc;
use std::sync::mpsc::Sender;

use serde::{Deserialize, Serialize};
use verbatim_model::TraceId;
use verbatim_protocol::peer::{
    NodeWindow, Object, OutpostTell, PeerGeneration, ProcessKey, RequestNumber, Time,
};

use super::ending::{Ended, Ending, Gone};
use super::pair::Paired;
use super::question::Deliver;
use crate::features::Job;
use crate::machinery::commands_and_events::event::Event;
use crate::machinery::commands_and_events::event_data::On;
use crate::machinery::commands_and_events::events;
use crate::machinery::focus::FocusHandle;
use crate::machinery::jobs::queue::SharedTurn;
use crate::machinery::jobs::tickets::{Due, Notice};
use crate::machinery::reducer::harness::Answer;
use crate::machinery::settings_apps_and_rules::rules::Generation;

/// Makes the job of each event of a test's watch; `None` for one no
/// feature takes.
#[cfg(test)]
pub(crate) type Each = Box<dyn Fn(OutpostTell) -> Option<Job> + Send>;

/// What a watch's events become: data, so a watch is saved with Core's
/// records. The product's one watch is the committed focus's; a test's
/// holds a closure, and has no saved form.
#[derive(Serialize, Deserialize)]
pub(crate) enum Watcher {
    /// The committed focus's: each event is the focus's, as the event
    /// control this handle names.
    Focus(#[serde(with = "crate::machinery::saved::held")] FocusHandle),
    /// A test's: each event becomes the job its closure gives.
    #[cfg(test)]
    #[serde(skip)]
    Test(Each),
}

impl Watcher {
    /// The job of the event `tell`, to be judged by `rules`; `None` for one no feature takes.
    #[cfg_attr(
        not(test),
        expect(clippy::unnecessary_wraps, reason = "a test's watch may take no event")
    )]
    pub(crate) fn job(&self, tell: OutpostTell, rules: Arc<Generation>) -> Option<Job> {
        match self {
            Self::Focus(handle) => {
                let event = Event::followed(tell, On::Focus(handle.clone()), rules);
                Some(events::Job::new(event).into())
            }
            #[cfg(test)]
            Self::Test(each) => each(tell),
        }
    }
}

/// Who awaits a request, and until when, unless it lasts or another timer ends
/// it. A closure has no saved form, so the owner that holds one is skipped, and
/// the reducer gives its quiet token only while none is out
/// ([`Reducer::quiet`](crate::machinery::reducer::Reducer::quiet)).
#[derive(Serialize, Deserialize)]
pub(crate) enum Owner {
    /// What awaits steps.
    #[serde(skip)]
    Steps(StepsFor, Due),
    /// The record with its ticket, of a watch, which lasts.
    Watch(Watcher),
    /// The reducer, of a peer it probes.
    Ping(PeerGeneration, PingEnds),
    /// The reducer, of the listener's first `Barrier`, which it answers
    /// once its desktop registration is made: a fact of Core's readiness.
    Registration(PeerGeneration, Due),
    /// The reducer, of a reader asked whether it is idle.
    Barrier(PeerGeneration, Due),
}

/// Who awaits steps.
pub(crate) enum StepsFor {
    /// The running job, whose turn their answer ends.
    Front(Deliver<()>, SharedTurn),
    /// The record with its ticket.
    Call(Deliver<Job>),
    /// A control request, answered as their ending arrives.
    Control(Deliver<Answer>),
}

/// What ends a ping that its run does not answer.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) enum PingEnds {
    /// The start's own timer, of a run's first.
    WithStart,
    /// Its own.
    At(Due),
}

impl Owner {
    /// Whether it awaits work Core waits on: not a watch, which lasts, nor a
    /// ping, which is liveness, nor a barrier, which asks for idleness.
    pub(crate) const fn is_work(&self) -> bool {
        match self {
            Self::Steps(StepsFor::Front(..) | StepsFor::Call(_), _) | Self::Registration(..) => {
                true
            }
            Self::Steps(StepsFor::Control(_), _)
            | Self::Watch(_)
            | Self::Ping(..)
            | Self::Barrier(..) => false,
        }
    }

    /// The reader asked whether it is idle, of a barrier alone.
    pub(crate) const fn barrier(&self) -> Option<PeerGeneration> {
        match self {
            Self::Barrier(reader, _) => Some(*reader),
            Self::Steps(..) | Self::Watch(_) | Self::Ping(..) | Self::Registration(..) => None,
        }
    }

    /// When Core stops waiting for its request; `None` for one that lasts, or
    /// that its run's start ends.
    const fn due(&self) -> Option<&Due> {
        match self {
            Self::Steps(_, due)
            | Self::Ping(_, PingEnds::At(due))
            | Self::Registration(_, due)
            | Self::Barrier(_, due) => Some(due),
            Self::Watch(_) | Self::Ping(_, PingEnds::WithStart) => None,
        }
    }
}

impl fmt::Debug for Owner {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Steps(StepsFor::Front(..), _) => "front",
            Self::Steps(StepsFor::Call(_), _) => "call",
            Self::Steps(StepsFor::Control(_), _) => "control",
            Self::Watch(_) => "watch",
            Self::Ping(..) => "ping",
            Self::Registration(..) => "registration",
            Self::Barrier(..) => "barrier",
        })
    }
}

/// What is kept of a request, sent or not.
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Out {
    pub(super) owner: Owner,
    /// The objects it names, which its reader keeps while it is out.
    #[serde(with = "crate::machinery::saved::held", rename = "_names")]
    pub(super) names: Vec<Arc<Object>>,
    /// The program it is about.
    pub(super) program: Option<ProcessKey>,
    pub(super) window: Option<NodeWindow>,
    /// When it was sent, or made, while it waits for its peer.
    pub(super) sent: Time,
    /// The trace of the work that asked it, which its message carries.
    pub(super) trace: TraceId,
}

/// What a request's call is about, by which one is in another's way.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct CallPlace {
    pub(super) program: ProcessKey,
    pub(super) window: NodeWindow,
}

impl Out {
    /// One that `owner` awaits, which is about nothing, made at `now` for the
    /// trace `trace`.
    pub(super) const fn new(owner: Owner, now: Time, trace: TraceId) -> Self {
        Self {
            owner,
            names: Vec::new(),
            program: None,
            window: None,
            sent: now,
            trace,
        }
    }

    /// What its call is about.
    pub(super) fn about(&self) -> Option<CallPlace> {
        Some(CallPlace {
            program: self.program?,
            window: self.window.clone()?,
        })
    }

    /// Its window, unless it is a watch, whose worker absorbs the wait.
    pub(super) const fn judged_by(&self) -> Option<&NodeWindow> {
        match self.owner {
            Owner::Watch(_) => None,
            Owner::Steps(..) | Owner::Ping(..) | Owner::Registration(..) | Owner::Barrier(..) => {
                self.window.as_ref()
            }
        }
    }

    /// It, the request `number`, as one that has not ended.
    pub(super) fn unended(&self, number: RequestNumber) -> Unended<'_> {
        Unended {
            number,
            owner: &self.owner,
            window: self.judged_by(),
            due: self.owner.due(),
        }
    }
}

/// A request that has not ended, sent or not.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Unended<'a> {
    pub(in crate::machinery) number: RequestNumber,
    pub(in crate::machinery) owner: &'a Owner,
    /// The window a check judges it by.
    pub(in crate::machinery) window: Option<&'a NodeWindow>,
    /// When Core stops waiting for it, if a timer of its own says.
    pub(in crate::machinery) due: Option<&'a Due>,
}

/// A request not sent.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Unsent {
    pub(super) number: RequestNumber,
    /// The time its message carries, at which its owner's time fires.
    pub(super) deadline: Option<Time>,
    /// The ask, as the pair of the address it waits at takes it.
    pub(super) ask: Paired,
    pub(super) out: Out,
}

impl Unsent {
    /// The reducer's own ask `ask`, the request `number`, which `owner` awaits
    /// until `at`, made at `now` on the trace `trace`.
    pub(crate) fn own(
        (number, at): (RequestNumber, Time),
        ask: Paired,
        owner: Owner,
        (trace, now): (TraceId, Time),
    ) -> Self {
        Self {
            number,
            deadline: Some(at),
            ask,
            out: Out::new(owner, now, trace),
        }
    }

    /// The running job's turn, when it was made and its trace, for one that
    /// the running job awaits.
    pub(crate) const fn front(&self) -> Option<(&SharedTurn, Time, TraceId)> {
        if let Owner::Steps(StepsFor::Front(_, turn), _) = &self.out.owner {
            Some((turn, self.out.sent, self.out.trace))
        } else {
            None
        }
    }

    /// Ends it, as its reader ended before it was sent.
    pub(crate) fn reader_gone(self, why: Gone) -> Ended {
        self.out.end(self.number, Ending::ReaderGone(why))
    }
}

/// The requests that wait for a run of a reader to be up, in the order they
/// were asked. None was sent, so the run is told of none that ends. Each leaves
/// by a call here; one still in it as it is dropped has no ending, which is a
/// defect, and the drop has the reducer log it.
#[derive(Debug, Serialize, Deserialize)]
pub(crate) struct Backlog {
    waiting: Vec<Unsent>,
    #[serde(with = "crate::machinery::saved::notices")]
    drops: Sender<Notice>,
}

impl Drop for Backlog {
    fn drop(&mut self) {
        for lost in &self.waiting {
            // With the reducer gone there is no one to notice.
            let _ = self.drops.send(Notice::Lost(lost.number));
        }
    }
}

impl Backlog {
    /// One in which none waits, whose drop sends `drops` what is lost.
    pub(crate) const fn new(drops: Sender<Notice>) -> Self {
        Self {
            waiting: Vec::new(),
            drops,
        }
    }

    /// `unsent` waits behind those that do.
    pub(crate) fn push(&mut self, unsent: Unsent) {
        self.waiting.push(unsent);
    }

    /// All of them, in order, to be sent to the run that is up.
    pub(crate) fn into_unsent(mut self) -> Vec<Unsent> {
        std::mem::take(&mut self.waiting)
    }

    /// Ends the request `number`, if it waits here.
    pub(crate) fn end(&mut self, number: RequestNumber, ending: Ending) -> Option<Ended> {
        Some(self.take(number)?.out.end(number, ending))
    }

    /// Drops the request `number`, which nobody awaits; whether it waited here.
    pub(crate) fn let_go(&mut self, number: RequestNumber) -> bool {
        self.take(number).is_some()
    }

    fn take(&mut self, number: RequestNumber) -> Option<Unsent> {
        let mut waiting = self.waiting.iter();
        let at = waiting.position(|unsent| unsent.number == number)?;
        Some(self.waiting.remove(at))
    }

    /// Ends all of them, each as it is taken, as the run ended.
    pub(crate) fn reader_gone(self, why: Gone) -> impl Iterator<Item = Ended> {
        let waiting = self.into_unsent().into_iter();
        waiting.map(move |unsent| unsent.reader_gone(why))
    }

    /// Each of them.
    pub(crate) fn unended(&self) -> impl Iterator<Item = Unended<'_>> {
        let waiting = self.waiting.iter();
        waiting.map(|unsent| unsent.out.unended(unsent.number))
    }
}
