//! A request made: who awaits it, what it is about and until when, before its
//! reader is up and after.

use std::fmt;
use std::sync::Arc;

use serde::ser::SerializeStruct;
use serde::{Deserialize, Serialize, Serializer};
use verbatim_model::TraceId;
use verbatim_protocol::peer::{
    NodeWindow, Object, OutpostTell, PeerGeneration, ProcessKey, RequestNumber, Time,
};

use super::ending::{Ended, Ending, Gone};
use super::question::Deliver;
use crate::features::Job;
use crate::machinery::commands_and_events::event::Event;
use crate::machinery::commands_and_events::event_data::On;
use crate::machinery::commands_and_events::events;
use crate::machinery::focus::FocusHandle;
use crate::machinery::jobs::queue::SharedTurn;
use crate::machinery::jobs::tickets::Due;
use crate::machinery::processes::links::Paired;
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

/// Who awaits a request. A closure has no saved form, so the owners that
/// hold one are skipped, and the reducer gives its quiet token only while
/// none is out ([`Reducer::quiet`](crate::machinery::reducer::Reducer::quiet)).
#[derive(Serialize, Deserialize)]
pub(crate) enum Owner {
    /// The running job, whose turn its answer ends.
    #[serde(skip)]
    Front(Deliver<()>, SharedTurn),
    /// The record with its ticket.
    #[serde(skip)]
    Call(Deliver<Job>),
    /// The same, of a watch.
    Watch(Watcher),
    /// The reducer, of a peer it probes.
    Ping(PeerGeneration),
    /// The reducer, of the listener's first `Barrier`, which it answers
    /// once its desktop registration is made: a fact of Core's readiness.
    Registration(PeerGeneration),
    /// The reducer, of a reader asked whether it is idle.
    Barrier(PeerGeneration),
    /// A control request, answered as its ending arrives.
    #[serde(skip)]
    Control(Deliver<Answer>),
}

impl Owner {
    /// Whether it awaits work Core waits on: not a watch, which lasts, nor a
    /// ping, which is liveness, nor a barrier, which asks for idleness.
    pub(crate) const fn is_work(&self) -> bool {
        match self {
            Self::Front(..) | Self::Call(_) | Self::Registration(_) => true,
            Self::Watch(_) | Self::Ping(_) | Self::Barrier(_) | Self::Control(_) => false,
        }
    }

    /// The reader asked whether it is idle, of a barrier alone.
    pub(crate) const fn barrier(&self) -> Option<PeerGeneration> {
        match self {
            Self::Barrier(reader) => Some(*reader),
            Self::Front(..)
            | Self::Call(_)
            | Self::Watch(_)
            | Self::Ping(_)
            | Self::Registration(_)
            | Self::Control(_) => None,
        }
    }
}

impl fmt::Debug for Owner {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::Front(..) => "front",
            Self::Call(_) => "call",
            Self::Watch(_) => "watch",
            Self::Ping(_) => "ping",
            Self::Registration(_) => "registration",
            Self::Barrier(_) => "barrier",
            Self::Control(_) => "control",
        })
    }
}

/// What is kept of a request, with its time limit as `L`: a [`Limit`] until it
/// is sent, and from then on its timer alone.
#[derive(Debug, Serialize, Deserialize)]
pub(super) struct Out<L = Due> {
    pub(super) owner: Owner,
    /// The objects it names, which its reader keeps while it is out.
    #[serde(with = "crate::machinery::saved::held", rename = "_names")]
    pub(super) names: Vec<Arc<Object>>,
    /// The program it is about.
    pub(super) program: Option<ProcessKey>,
    pub(super) window: Option<NodeWindow>,
    /// When it was sent, or made, while it waits for its peer.
    pub(super) sent: Time,
    /// When Core stops waiting for it; `None` for one that lasts.
    pub(super) due: Option<L>,
    /// The trace of the work that asked it, which its message carries.
    pub(super) trace: TraceId,
}

/// What a request's call is about, by which one is in another's way.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct CallPlace {
    pub(super) program: ProcessKey,
    pub(super) window: NodeWindow,
}

impl<L> Out<L> {
    /// One that `owner` awaits, which is about nothing and lasts, made at `now`
    /// for the trace `trace`.
    pub(super) const fn new(owner: Owner, now: Time, trace: TraceId) -> Self {
        Self {
            owner,
            names: Vec::new(),
            program: None,
            window: None,
            sent: now,
            due: None,
            trace,
        }
    }

    /// The same, with `due` for its time limit.
    pub(super) fn until<M>(self, due: Option<M>) -> Out<M> {
        Out {
            owner: self.owner,
            names: self.names,
            program: self.program,
            window: self.window,
            sent: self.sent,
            due,
            trace: self.trace,
        }
    }

    /// What its call is about.
    pub(super) fn about(&self) -> Option<CallPlace> {
        Some(CallPlace {
            program: self.program?,
            window: self.window.clone()?,
        })
    }

    /// Its window, unless it has no due time, as a watch has none: its
    /// worker absorbs the wait.
    pub(super) fn judged_by(&self) -> Option<&NodeWindow> {
        self.window.as_ref().filter(|_| self.due.is_some())
    }

    /// It, the request `number`, as one that has not ended, whose time limit
    /// has the timer `timer` gives.
    pub(super) fn awaited(&self, number: RequestNumber, timer: fn(&L) -> &Due) -> Awaited<'_> {
        Awaited {
            number,
            owner: &self.owner,
            window: self.judged_by(),
            due: self.due.as_ref().map(timer),
        }
    }
}

/// A request that has not ended, sent or not.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Awaited<'a> {
    pub(crate) number: RequestNumber,
    pub(crate) owner: &'a Owner,
    /// The window a check judges it by.
    pub(crate) window: Option<&'a NodeWindow>,
    /// When Core stops waiting for it; `None` for one that lasts.
    pub(crate) due: Option<&'a Due>,
}

/// When Core stops waiting for a request: the time its message carries, and
/// the timer that fires then, which is all a sent one keeps.
#[derive(Debug)]
pub(crate) struct Limit {
    pub(crate) at: Time,
    pub(crate) timer: Due,
}

/// Saved as its timer alone, whose time an [`Unsent`] saves beside it.
impl Serialize for Limit {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.timer.serialize(serializer)
    }
}

/// A request not sent.
#[derive(Debug, Deserialize)]
#[serde(try_from = "SavedUnsent")]
pub(crate) struct Unsent {
    pub(super) number: RequestNumber,
    /// The ask, as the pair of the address it waits at takes it.
    pub(super) ask: Paired,
    pub(super) out: Out<Limit>,
}

impl Unsent {
    /// The reducer's own ask `ask`, which `owner` awaits until `limit`, made at
    /// `now` on the trace `trace`.
    pub(crate) fn own(
        (number, limit): (RequestNumber, Limit),
        ask: Paired,
        owner: Owner,
        (trace, now): (TraceId, Time),
    ) -> Self {
        let mut out = Out::new(owner, now, trace);
        out.due = Some(limit);
        Self { number, ask, out }
    }

    /// The running job's turn, when it was made and its trace, for one that
    /// the running job awaits.
    pub(crate) const fn front(&self) -> Option<(&SharedTurn, Time, TraceId)> {
        if let Owner::Front(_, turn) = &self.out.owner {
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

/// The saved form of [`Unsent`], which holds its limit's two halves apart.
#[derive(Deserialize)]
struct SavedUnsent {
    number: RequestNumber,
    deadline: Option<Time>,
    ask: Paired,
    out: Out,
}

impl Serialize for Unsent {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut saved = serializer.serialize_struct("Unsent", 4)?;
        saved.serialize_field("number", &self.number)?;
        let deadline = self.out.due.as_ref().map(|limit| limit.at);
        saved.serialize_field("deadline", &deadline)?;
        saved.serialize_field("ask", &self.ask)?;
        saved.serialize_field("out", &self.out)?;
        saved.end()
    }
}

impl TryFrom<SavedUnsent> for Unsent {
    type Error = &'static str;

    fn try_from(saved: SavedUnsent) -> Result<Self, Self::Error> {
        let (number, ask, mut out) = (saved.number, saved.ask, saved.out);
        let due = match (saved.deadline, out.due.take()) {
            (Some(at), Some(timer)) => Some(Limit { at, timer }),
            (None, None) => None,
            (Some(_), None) | (None, Some(_)) => return Err("a time limit with half of it gone"),
        };
        let out = out.until(due);
        Ok(Self { number, ask, out })
    }
}

/// The requests that wait for a run of a reader to be up, in the order they
/// were asked. None was sent, so the run is told of none that ends.
#[derive(Debug, Default, Serialize, Deserialize)]
pub(crate) struct Waiting(Vec<Unsent>);

impl Waiting {
    /// `unsent` waits behind those that do.
    pub(crate) fn push(&mut self, unsent: Unsent) {
        self.0.push(unsent);
    }

    /// All of them, in order, to be sent to the run that is up.
    pub(crate) fn into_unsent(self) -> Vec<Unsent> {
        self.0
    }

    /// Ends the request `number`, if it waits here.
    pub(crate) fn end(&mut self, number: RequestNumber, ending: Ending<'_>) -> Option<Ended> {
        Some(self.take(number)?.out.end(number, ending))
    }

    /// Drops the request `number`, which nobody awaits; whether it waited here.
    pub(crate) fn let_go(&mut self, number: RequestNumber) -> bool {
        self.take(number).is_some()
    }

    fn take(&mut self, number: RequestNumber) -> Option<Unsent> {
        let at = self.0.iter().position(|unsent| unsent.number == number)?;
        Some(self.0.remove(at))
    }

    /// Ends all of them, each as it is taken, as the run ended.
    pub(crate) fn reader_gone(self, why: Gone) -> impl Iterator<Item = Ended> {
        self.0
            .into_iter()
            .map(move |unsent| unsent.reader_gone(why))
    }

    /// Each of them.
    pub(crate) fn awaited(&self) -> impl Iterator<Item = Awaited<'_>> {
        self.0
            .iter()
            .map(|unsent| unsent.out.awaited(unsent.number, |limit| &limit.timer))
    }
}
