//! A request out: what it asked, who asked it, and how it ended.

use std::fmt;
use std::sync::Arc;
use std::sync::mpsc::Sender;

use verbatim_model::TraceId;
use verbatim_protocol::peer::batch::{Malformed, Results};
use verbatim_protocol::peer::plan::Prepared;
use verbatim_protocol::peer::walk::Budget;
use verbatim_protocol::peer::{
    Follow, Holding, NodeWindow, Object, OutpostTell, PeerGeneration, ProcessKey, RequestNumber,
    Time, Unanswered,
};

use super::pair::{Question, Replied};
use crate::features::Job;
use crate::machinery::commands_and_events::event::Event;
use crate::machinery::commands_and_events::event_data::On;
use crate::machinery::commands_and_events::events;
use crate::machinery::focus::FocusHandle;
use crate::machinery::jobs::queue::SharedTurn;
use crate::machinery::jobs::tickets::{Due, Notice};
use crate::machinery::reducer::harness::Answer;
use crate::machinery::settings_apps_and_rules::rules::Generation;

/// How a request ended without a result, as the reducer alone knows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Halt {
    /// It had none, for this reason.
    Unanswered(Unanswered),
    /// Its peer refused it, or Core did, unsent, as one its peer does not
    /// take.
    Refused,
    /// Its peer ended it with no answer: a follow, as what it follows is
    /// gone, or a request whose work failed.
    Ended,
    /// A command that joined withdrew its caret pass's ask.
    Withdrawn,
}

impl From<Unanswered> for Halt {
    fn from(why: Unanswered) -> Self {
        Self::Unanswered(why)
    }
}

/// How a request ended, with its result not yet parsed.
pub(crate) type Ending = Result<Replied, Halt>;

/// What a request's ending gave.
pub(crate) struct Delivered<T> {
    /// The job that takes the outcome; nothing for the front entry, which has
    /// taken its own.
    pub(in crate::machinery) outcome: T,
    /// Why its result did not parse.
    pub(in crate::machinery) malformed: Option<Malformed>,
}

/// Parses a request's steps' results, their references held by the holding
/// beside them, and hands its outcome on.
pub(crate) type Deliver<T> =
    Box<dyn FnOnce(Result<(Results, Holding<'_>), Halt>) -> Delivered<T> + Send>;

/// Makes the job of each event of a test's watch; `None` for one no
/// feature takes.
#[cfg(test)]
pub(crate) type Each = Box<dyn Fn(OutpostTell) -> Option<Job> + Send>;

/// What a watch's events become: data, so a watch is saved with Core's
/// records. The product's one watch is the committed focus's; a test's
/// holds a closure, and has no saved form.
#[derive(serde::Serialize, serde::Deserialize)]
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
    pub(in crate::machinery) fn job(
        &self,
        tell: OutpostTell,
        rules: Arc<Generation>,
    ) -> Option<Job> {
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

/// How many objects of one reader Core holds before it is logged: one full
/// read, the one it replaces, and everything else.
pub(in crate::machinery) fn most_held() -> usize {
    Budget::MAX.get().saturating_mul(3)
}

/// A request made and not yet sent, and what takes its results. The question
/// holds what it names until it is turned to the reader it goes to.
pub(crate) struct Posed<T> {
    pub(in crate::machinery) number: RequestNumber,
    pub(in crate::machinery) asked: Result<Question, Malformed>,
    /// The window of the thing it is about.
    pub(in crate::machinery) window: Option<NodeWindow>,
    pub(in crate::machinery) deliver: T,
}

impl<T> Posed<Deliver<T>> {
    /// The request `number` that asks `asked` about a thing in `window`, whose
    /// outcome `deliver` hands on. A caret pass's withdrawal by a command is
    /// what `withdrawn` gives; for any other request, which none withdraws
    /// so, it breaks the protocol.
    pub(in crate::machinery) fn new<A: 'static, F: From<Unanswered> + 'static>(
        asked: Prepared<A, F>,
        window: Option<NodeWindow>,
        number: RequestNumber,
        notices: Sender<Notice>,
        withdrawn: fn() -> Option<F>,
        deliver: impl FnOnce(Result<A, F>) -> T + Send + 'static,
    ) -> Self {
        let (asked, parse) = asked.into_batch();
        let deliver: Deliver<T> = Box::new(move |answered| {
            let mut malformed = None;
            let misread = Box::new(move || {
                // With the reducer gone there is no one to notice.
                let _ = notices.send(Notice::Misread(number));
            });
            let mut broke = |why| {
                malformed = Some(why);
                Err(Unanswered::Malformed.into())
            };
            let outcome = match answered {
                Ok((results, mut by)) => {
                    parse(results, misread, &mut by).unwrap_or_else(&mut broke)
                }
                Err(Halt::Refused) => broke(Malformed::Kind),
                Err(Halt::Unanswered(why)) => Err(why.into()),
                // A request whose work failed in its reader is answered as
                // its reader's end is (Claude, 2026-12-08).
                Err(Halt::Ended) => Err(Unanswered::ReaderEnded.into()),
                Err(Halt::Withdrawn) => withdrawn().map_or_else(|| broke(Malformed::Kind), Err),
            };
            Delivered {
                outcome: deliver(outcome),
                malformed,
            }
        });
        Self {
            number,
            asked: asked.map(Question::Steps),
            window,
            deliver,
        }
    }
}

impl Posed<Watcher> {
    /// The watch `number` that `follow` opens on a thing in `window`.
    pub(in crate::machinery) fn watch(
        follow: Follow,
        window: Option<NodeWindow>,
        number: RequestNumber,
        watcher: Watcher,
    ) -> Self {
        Self {
            number,
            asked: Ok(Question::Follow(follow)),
            window,
            deliver: watcher,
        }
    }
}

/// Who awaits a request. A closure has no saved form, so the owners that
/// hold one are skipped, and the reducer gives its quiet token only while
/// none is out ([`Reducer::quiet`](crate::machinery::reducer::Reducer::quiet)).
#[derive(serde::Serialize, serde::Deserialize)]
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

/// A request out to a peer.
#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct Out {
    pub(in crate::machinery) owner: Owner,
    /// The objects it names, which its reader keeps while it is out.
    #[serde(with = "crate::machinery::saved::held")]
    pub(in crate::machinery) _names: Vec<Arc<Object>>,
    /// The program it is about.
    pub(in crate::machinery) program: Option<ProcessKey>,
    pub(in crate::machinery) window: Option<NodeWindow>,
    /// When it was sent, which one waiting for its peer has yet to be.
    pub(in crate::machinery) sent: Time,
    /// When Core stops waiting for it; `None` for one that lasts.
    pub(in crate::machinery) due: Option<Due>,
    /// The trace of the work that asked it, which its message carries.
    pub(in crate::machinery) trace: TraceId,
}

/// What a request's call is about, by which one is in another's way.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery) struct CallPlace {
    pub(in crate::machinery) program: ProcessKey,
    pub(in crate::machinery) window: NodeWindow,
}

impl Out {
    /// Whether it is work Core waits on: not a watch, which lasts, nor a
    /// ping, which is liveness, nor a barrier, which asks for idleness.
    pub(in crate::machinery) const fn is_work(&self) -> bool {
        match self.owner {
            Owner::Front(..) | Owner::Call(_) | Owner::Registration(_) => true,
            Owner::Watch(_) | Owner::Ping(_) | Owner::Barrier(_) | Owner::Control(_) => false,
        }
    }

    /// When Core stops waiting for it, `None` for one that lasts.
    pub(in crate::machinery) const fn due(&self) -> Option<&Due> {
        self.due.as_ref()
    }

    /// What its call is about.
    pub(in crate::machinery) fn about(&self) -> Option<CallPlace> {
        Some(CallPlace {
            program: self.program?,
            window: self.window.clone()?,
        })
    }

    /// Its window, unless it has no due time, as a watch has none: its
    /// worker absorbs the wait.
    pub(in crate::machinery) fn judged_by(&self) -> Option<&NodeWindow> {
        self.window.as_ref().filter(|_| self.due.is_some())
    }
}

impl fmt::Debug for Out {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self.owner {
            Owner::Front(..) => "Out(front)",
            Owner::Call(_) => "Out(call)",
            Owner::Watch(_) => "Out(watch)",
            Owner::Ping(_) => "Out(ping)",
            Owner::Registration(_) => "Out(registration)",
            Owner::Barrier(_) => "Out(barrier)",
            Owner::Control(_) => "Out(control)",
        })
    }
}
