//! A request out: what it asked, who asked it, and how it ended.

use std::fmt;
use std::sync::Arc;
use std::sync::mpsc::Sender;

use verbatim_protocol::peer::batch::{MAX_NODES, Malformed};
use verbatim_protocol::peer::plan::Prepared;
use verbatim_protocol::peer::{
    Follow, NamesIds, NodeWindow, Object, OutpostTell, PeerGeneration, ProcessKey, RequestNumber,
    Time, Unanswered,
};

use super::pair::{Asking, Replied};
use crate::features::Job;
use crate::machinery::harness::Answer;
use crate::machinery::queue::SharedTurn;
use crate::machinery::tickets::{Due, Notice};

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

/// Parses a request's result and hands its outcome on.
pub(crate) type Deliver<T> = Box<dyn FnOnce(Ending) -> Delivered<T> + Send>;

/// Makes the job of each event of a watch; `None` for one no feature takes.
pub(crate) type Each = Box<dyn Fn(OutpostTell) -> Option<Job> + Send>;

/// The objects a request's steps name; `None` for a reference that is not
/// Core's own, which only a defect could give a job.
pub(in crate::machinery) type Names = Vec<Option<Arc<Object>>>;

/// How many objects of one reader Core holds before it is logged: one full
/// read, the one it replaces, and everything else.
pub(in crate::machinery) const MOST_HELD: u32 = 3 * MAX_NODES;

/// A request made and not yet sent, and what takes its results.
pub(crate) struct Posed<T> {
    pub(in crate::machinery) number: RequestNumber,
    pub(in crate::machinery) asked: Result<Asking, Malformed>,
    pub(in crate::machinery) names: Names,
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
        let (mut asked, parse) = asked.into_batch();
        let deliver: Deliver<T> = Box::new(move |ending| {
            let mut malformed = None;
            let misread = Box::new(move || {
                // With the reducer gone there is no one to notice.
                let _ = notices.send(Notice::Misread(number));
            });
            let mut broke = |why| {
                malformed = Some(why);
                Err(Unanswered::Malformed.into())
            };
            let outcome = match ending {
                Ok(Replied::Steps(results)) => parse(results, misread).unwrap_or_else(&mut broke),
                Ok(Replied::Pong(_) | Replied::Idle) | Err(Halt::Refused) => broke(Malformed::Kind),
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
        // A batch refused unsent names nothing that travels.
        let names = asked.as_mut().map_or_else(|_| Names::new(), released);
        Self {
            number,
            asked: asked.map(Asking::Steps),
            names,
            window,
            deliver,
        }
    }
}

impl Posed<Each> {
    /// The watch `number` that `follow` opens on a thing in `window`.
    pub(in crate::machinery) fn watch(
        mut follow: Follow,
        window: Option<NodeWindow>,
        number: RequestNumber,
        each: Each,
    ) -> Self {
        let names = released(&mut follow);
        Self {
            number,
            asked: Ok(Asking::Follow(follow)),
            names,
            window,
            deliver: each,
        }
    }
}

/// The objects `asked` names, which then travel in it.
fn released(asked: &mut impl NamesIds) -> Names {
    let mut names = Names::new();
    asked.names_ids(&mut |named| names.push(named.release()));
    names
}

/// What is `asked` of `generation`, to which the objects of any other run are
/// ids that name nothing.
///
/// # Errors
///
/// The rule a batch that breaks a rule of the protocol breaks.
pub(in crate::machinery) fn batch(
    asked: Result<Asking, Malformed>,
    names: &Names,
    generation: PeerGeneration,
) -> Result<Asking, Malformed> {
    let mut batch = asked?;
    // The batch gives its references in the order their objects were taken.
    let mut objects = names.iter();
    batch.names_ids(&mut |named| {
        let object = objects.next().and_then(Option::as_ref);
        if object.is_none_or(|object| object.of() != generation) {
            named.disown();
        }
    });
    Ok(batch)
}

/// Who awaits a request.
pub(crate) enum Owner {
    /// The running job, whose turn its answer ends.
    Front(Deliver<()>, SharedTurn),
    /// The record with its ticket.
    Call(Deliver<Job>),
    /// The same, of a watch.
    Watch(Each),
    /// The reducer, of a peer it probes.
    Ping(PeerGeneration),
    /// The reducer, of the listener's first `Barrier`, which it answers
    /// once its desktop registration is made: a fact of Core's readiness.
    Registration(PeerGeneration),
    /// The reducer, of a reader asked whether it is idle.
    Barrier(PeerGeneration),
    /// A control request, answered as its ending arrives.
    Control(Deliver<Answer>),
}

/// A request out to a peer.
pub(crate) struct Out {
    pub(in crate::machinery) owner: Owner,
    /// The objects it names, which its reader keeps while it is out.
    pub(in crate::machinery) _names: Names,
    /// The program it is about.
    pub(in crate::machinery) program: Option<ProcessKey>,
    pub(in crate::machinery) window: Option<NodeWindow>,
    /// When it was sent, which one waiting for its peer has yet to be.
    pub(in crate::machinery) sent: Time,
    /// When Core stops waiting for it; `None` for one that lasts.
    pub(in crate::machinery) due: Option<Due>,
}

/// What a request's call is about, by which one is in another's way.
#[derive(Clone, Debug)]
pub(in crate::machinery) struct About {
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

    /// The program it is about, if known.
    pub(in crate::machinery) const fn program(&self) -> Option<ProcessKey> {
        self.program
    }

    /// What its call is about.
    pub(in crate::machinery) fn about(&self) -> Option<About> {
        Some(About {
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
