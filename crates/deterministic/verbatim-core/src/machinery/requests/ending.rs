//! How a request ends, and what its awaiter is given as it does.

use verbatim_model::TraceId;
use verbatim_model::objects::Probe;
use verbatim_protocol::peer::batch::{Malformed, Results};
use verbatim_protocol::peer::{
    CancelReason, HeldObjects, Holding, Outcome, PeerGeneration, ProcessKey, RequestNumber, Spent,
    Time, Unanswered,
};

use super::out::{Out, Owner, StepsFor};
use super::question::Replied;
use crate::features::Job;
use crate::machinery::jobs::queue::SharedTurn;
use crate::machinery::reducer::harness::Answer;

/// Why no reader is there to answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Gone {
    /// The reader ended.
    Reader,
    /// The program it reads is gone, or is none that can be read.
    Program,
}

/// How a request no run answered ends, which only its one ending is given.
#[derive(Clone, Copy)]
pub(crate) enum Ending {
    /// Its time is up, or its window is hung.
    TimedOut,
    /// A command that joined withdrew its caret pass's ask.
    Withdrawn,
    /// The user left what the running job asked about.
    Left,
    /// The user left it, and it is in the way of a newer one.
    InTheWay,
    /// No reader is there to answer it.
    ReaderGone(Gone),
    /// The shell did not write it, as its window is hung.
    NotWritten,
    /// Core did not send it, as it breaks the protocol or its reader does not
    /// take its kind.
    NotAskable,
}

impl Ending {
    /// What a run that was sent the request is told, at the end of the step;
    /// `None` when it is told nothing.
    pub(super) const fn told(self) -> Option<CancelReason> {
        match self {
            Self::TimedOut | Self::Withdrawn | Self::Left => Some(CancelReason::Withdrawn),
            Self::InTheWay => Some(CancelReason::ForegroundStop),
            Self::ReaderGone(_) | Self::NotWritten | Self::NotAskable => None,
        }
    }

    /// Why its awaiter has no answer.
    pub(super) const fn halt(self) -> Halt {
        Halt::Unanswered(match self {
            Self::TimedOut | Self::NotWritten => Unanswered::NotResponding,
            Self::Left | Self::InTheWay => Unanswered::Left,
            Self::ReaderGone(Gone::Reader) => Unanswered::ReaderEnded,
            Self::ReaderGone(Gone::Program) => Unanswered::NotThere,
            Self::Withdrawn => return Halt::Withdrawn,
            Self::NotAskable => return Halt::Refused,
        })
    }
}

/// How a request ended without a result, as its awaiter is told.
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

/// What a request ended with, its result not parsed.
pub(crate) type Reply = Result<Replied, Halt>;

/// A request that ended, for its one awaiter to be given that.
#[must_use = "its awaiter is given nothing else"]
pub(crate) struct Ended {
    pub(in crate::machinery) number: RequestNumber,
    /// The trace of the work that asked it.
    pub(in crate::machinery) trace: TraceId,
    /// When it was sent, or made, for one never sent.
    pub(in crate::machinery) sent: Time,
    /// The run that answered, and what it spent on it; `None` for one that
    /// ended unanswered.
    pub(in crate::machinery) answered: Option<(PeerGeneration, Spent)>,
    pub(in crate::machinery) given: Given,
}

/// What each awaiter is given of its request's ending.
pub(crate) enum Given {
    /// The running job, whose turn this is, was handed the outcome.
    Front(Probes, SharedTurn),
    /// A record is given this job.
    Call((Job, Probes)),
    /// A control request is given this answer.
    Control((Answer, Probes)),
    /// A watch ended.
    Watch(Reply),
    /// The ping of this run ended.
    Ping(PeerGeneration, Reply),
    /// The first barrier of this listener ended.
    Registration(PeerGeneration, Reply),
    /// The barrier of this reader ended.
    Barrier(PeerGeneration, Reply),
}

/// The probes an answer says were made, none of a request with no result; or
/// why the result did not parse.
pub(crate) type Probes = Result<Vec<Probe>, Malformed>;

impl Out {
    /// Ends it, the request `number`, unanswered, as `ending` says.
    pub(super) fn end(self, number: RequestNumber, ending: Ending) -> Ended {
        self.give(number, None, Err(ending.halt()))
    }

    /// Ends it, the request `number`, as its run answered it, having spent
    /// `spent`: the references in its result are held in `objects`.
    pub(super) fn answered(
        self,
        number: RequestNumber,
        (objects, spent): (&mut HeldObjects, Spent),
        outcome: Outcome<Replied>,
    ) -> Ended {
        let by = (objects.run(), spent);
        let reply = match outcome {
            Outcome::Result(replied) => Ok((replied, objects)),
            Outcome::Refused => Err(Halt::Refused),
            Outcome::NotThere => Err(Unanswered::NotThere.into()),
            Outcome::NotResponding => Err(Unanswered::NotResponding.into()),
            Outcome::Ended => Err(Halt::Ended),
        };
        self.give(number, Some(by), reply)
    }

    fn give(
        self,
        number: RequestNumber,
        answered: Option<(PeerGeneration, Spent)>,
        reply: Result<(Replied, &mut HeldObjects), Halt>,
    ) -> Ended {
        let program = self.program;
        let bare = |reply: Result<(Replied, _), Halt>| reply.map(|(replied, _)| replied);
        let given = match self.owner {
            // The due time is dropped after the outcome is handed on, so that
            // the reducer hears of an answer misread before it.
            Owner::Steps(to, _due) => to.give(steps(program, reply)),
            Owner::Watch(_) => Given::Watch(bare(reply)),
            Owner::Ping(run, _) => Given::Ping(run, bare(reply)),
            Owner::Registration(run, _) => Given::Registration(run, bare(reply)),
            Owner::Barrier(run, _) => Given::Barrier(run, bare(reply)),
        };
        Ended {
            number,
            trace: self.trace,
            sent: self.sent,
            answered,
            given,
        }
    }
}

impl StepsFor {
    /// Hands on what its steps ended with.
    pub(super) fn give(self, reply: Result<(Results, Holding<'_>), Halt>) -> Given {
        match self {
            Self::Front(deliver, turn) => Given::Front(deliver(reply).1, turn),
            Self::Call(deliver) => Given::Call(deliver(reply)),
            Self::Control(deliver) => Given::Control(deliver(reply)),
        }
    }
}

/// What an awaiter of steps, of the request about `program`, parses.
fn steps(
    program: Option<ProcessKey>,
    reply: Result<(Replied, &mut HeldObjects), Halt>,
) -> Result<(Results, Holding<'_>), Halt> {
    match reply? {
        (Replied::Steps(results), objects) => Ok((results, objects.holding(program))),
        // No result of another kind answers steps.
        (Replied::Pong(_) | Replied::Idle, _) => Err(Halt::Refused),
    }
}
