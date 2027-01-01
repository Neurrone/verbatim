//! How a request ends, and what its awaiter is given as it does.

use verbatim_model::TraceId;
use verbatim_model::objects::Probe;
use verbatim_protocol::peer::batch::Malformed;
use verbatim_protocol::peer::{
    CancelReason, HeldObjects, Outcome, PeerGeneration, ProcessKey, RequestNumber, Spent, Time,
    Unanswered,
};

use super::out::{Out, Owner};
use super::question::{Deliver, Replied};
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

/// How a request ends, which only its one ending is given.
pub(crate) enum Ending<'a> {
    /// The run asked answered it. Only [`RunRequests`](super::RunRequests)
    /// makes one, of a request it holds.
    Answered(Answered<'a>),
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

/// What the run asked answered, with what Core holds of its objects.
pub(crate) struct Answered<'a> {
    pub(super) objects: &'a mut HeldObjects,
    pub(super) spent: Spent,
    pub(super) outcome: Outcome<Replied>,
}

impl<'a> Ending<'a> {
    /// What a run that was sent the request is told, at the end of the step;
    /// `None` when it is told nothing.
    pub(super) const fn told(&self) -> Option<CancelReason> {
        match self {
            Self::TimedOut | Self::Withdrawn | Self::Left => Some(CancelReason::Withdrawn),
            Self::InTheWay => Some(CancelReason::ForegroundStop),
            Self::Answered(_) | Self::ReaderGone(_) | Self::NotWritten | Self::NotAskable => None,
        }
    }

    /// What the awaiter takes, and of a run that answered what Core holds of
    /// its objects and what it spent.
    fn reply(self) -> (Reply, Option<(&'a mut HeldObjects, Spent)>) {
        let halt = match self {
            Self::Answered(Answered {
                objects,
                spent,
                outcome,
            }) => {
                let reply = Err(match outcome {
                    Outcome::Result(replied) => return (Ok(replied), Some((objects, spent))),
                    Outcome::Refused => Halt::Refused,
                    Outcome::NotThere => Unanswered::NotThere.into(),
                    Outcome::NotResponding => Unanswered::NotResponding.into(),
                    Outcome::Ended => Halt::Ended,
                });
                return (reply, Some((objects, spent)));
            }
            Self::TimedOut | Self::NotWritten => Unanswered::NotResponding.into(),
            Self::Withdrawn => Halt::Withdrawn,
            Self::Left | Self::InTheWay => Unanswered::Left.into(),
            Self::ReaderGone(Gone::Reader) => Unanswered::ReaderEnded.into(),
            Self::ReaderGone(Gone::Program) => Unanswered::NotThere.into(),
            Self::NotAskable => Halt::Refused,
        };
        (Err(halt), None)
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
    pub(crate) number: RequestNumber,
    /// The trace of the work that asked it.
    pub(crate) trace: TraceId,
    /// When it was sent, or made, for one never sent.
    pub(crate) sent: Time,
    /// The run that answered, and what it spent on it; `None` for one that
    /// ended unanswered.
    pub(crate) answered: Option<(PeerGeneration, Spent)>,
    pub(crate) given: Given,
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

impl<L> Out<L> {
    /// Ends it, the request `number`, as `ending` says: its result is parsed,
    /// the references in it held as the objects of the run that answered.
    pub(super) fn end(self, number: RequestNumber, ending: Ending<'_>) -> Ended {
        let (reply, by) = ending.reply();
        let answered = by.as_ref().map(|(objects, spent)| (objects.run(), *spent));
        let objects = by.map(|(objects, _)| objects);
        let program = self.program;
        let given = match self.owner {
            Owner::Front(deliver, turn) => {
                let ((), probes) = parsed(deliver, program, reply, objects);
                Given::Front(probes, turn)
            }
            Owner::Call(deliver) => Given::Call(parsed(deliver, program, reply, objects)),
            Owner::Control(deliver) => Given::Control(parsed(deliver, program, reply, objects)),
            Owner::Watch(_) => Given::Watch(reply),
            Owner::Ping(run) => Given::Ping(run, reply),
            Owner::Registration(run) => Given::Registration(run, reply),
            Owner::Barrier(run) => Given::Barrier(run, reply),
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

/// Has `deliver` parse what the request about `program` ended with.
fn parsed<T>(
    deliver: Deliver<T>,
    program: Option<ProcessKey>,
    reply: Reply,
    objects: Option<&mut HeldObjects>,
) -> (T, Probes) {
    deliver(match (reply, objects) {
        (Ok(Replied::Steps(results)), Some(objects)) => Ok((results, objects.holding(program))),
        // No result of another kind answers steps, and none comes of no
        // peer.
        (Ok(Replied::Steps(_) | Replied::Pong(_) | Replied::Idle), _) => Err(Halt::Refused),
        (Err(halt), _) => Err(halt),
    })
}
