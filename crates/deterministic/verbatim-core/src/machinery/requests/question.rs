//! A question as its job poses it, turned to the reader it goes to, and what
//! takes its answer.

use std::sync::mpsc::Sender;

use verbatim_model::TraceId;
use verbatim_protocol::peer::batch::{Batch, Malformed, Results, Vitals};
use verbatim_protocol::peer::plan::Prepared;
use verbatim_protocol::peer::{
    Addressed, Follow, Holding, ListenerResult, NodeWindow, OutpostResult, PeerGeneration,
    ProcessKey, RequestNumber, Taken, Time, Unanswered,
};

use super::ending::{Ended, Ending, Halt, Probes};
use super::out::{Out, Owner, Unsent, Watcher};
use super::pair::{Pair, Paired};
use crate::machinery::jobs::tickets::{Due, Notice};

/// What a job asks a reader, naming what Core holds, before the reader is
/// found: one plan for every pair. Core's own asks, a `Ping` and a `Barrier`,
/// are made as their pair's message from the start, so that none can name a
/// pair that does not take it.
enum Question {
    /// Steps from the shared list.
    Steps(Batch),
    /// Follow a node, an outpost's standing ask.
    Follow(Follow),
}

impl Question {
    /// The question turned to the run `run`, as the message of its pair `pair`,
    /// with what it held ([`Addressed::to`]); `None` for one the pair does not
    /// take.
    fn to(self, run: PeerGeneration, pair: Pair) -> (Option<Paired>, Taken) {
        match self {
            Self::Steps(batch) => {
                let (batch, taken) = Addressed::to(run, batch);
                (pair.steps(batch), taken)
            }
            Self::Follow(follow) => {
                let (follow, taken) = Addressed::to(run, follow);
                (pair.follow(follow), taken)
            }
        }
    }
}

/// What a child's request ended with, of any pair, as Core reads it.
#[derive(Debug)]
pub(crate) enum Replied {
    /// Steps' outcomes.
    Steps(Results),
    /// How the child is.
    Pong(Vitals),
    /// The child has no work left, which Core never asks.
    Idle,
}

impl From<ListenerResult> for Replied {
    fn from(result: ListenerResult) -> Self {
        match result {
            ListenerResult::Steps(results) => Self::Steps(results),
            ListenerResult::Pong(vitals) => Self::Pong(vitals),
            ListenerResult::Idle => Self::Idle,
        }
    }
}

impl From<OutpostResult> for Replied {
    fn from(result: OutpostResult) -> Self {
        match result {
            OutpostResult::Steps(results) => Self::Steps(results),
            OutpostResult::Pong(vitals) => Self::Pong(vitals),
            OutpostResult::Idle => Self::Idle,
        }
    }
}

/// Parses a request's steps' results, their references held by the holding
/// beside them, and hands its outcome on: what its awaiter takes of it, nothing
/// for the front entry, which has taken its own, and the probes made.
pub(crate) type Deliver<T> =
    Box<dyn FnOnce(Result<(Results, Holding<'_>), Halt>) -> (T, Probes) + Send>;

/// A request made and not yet sent, with who awaits it. The question holds
/// what it names until it is turned to the reader it goes to.
pub(crate) struct Posed {
    pub(in crate::machinery) number: RequestNumber,
    asked: Result<Question, Malformed>,
    /// The window of the thing it is about.
    window: Option<NodeWindow>,
    owner: Owner,
}

/// Why a question is not sent to the reader it was turned to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Unsendable {
    /// It breaks this rule of the protocol.
    Malformed(Malformed),
    /// Its kind is not the one its reader's pair takes.
    Unpaired,
}

/// A request as the run it goes to is asked it.
pub(crate) struct Turned {
    /// Whether it named an object by a reader's own id, a defect of its
    /// writer.
    pub(in crate::machinery) unheld: bool,
    /// The request; or why it is not sent, and its ending.
    pub(in crate::machinery) unsent: Result<Unsent, (Unsendable, Ended)>,
}

impl Posed {
    /// The request `number` that asks `asked` about a thing in `window`, whose
    /// outcome `deliver` hands on to the owner `owner` makes of it. A caret
    /// pass's withdrawal by a command is what `withdrawn` gives; for any other
    /// request, which none withdraws so, it breaks the protocol.
    pub(crate) fn new<T, A: 'static, F: From<Unanswered> + 'static>(
        asked: Prepared<A, F>,
        window: Option<NodeWindow>,
        number: RequestNumber,
        notices: Sender<Notice>,
        withdrawn: fn() -> Option<F>,
        deliver: impl FnOnce(Result<A, F>) -> T + Send + 'static,
        owner: impl FnOnce(Deliver<T>) -> Owner,
    ) -> Self {
        let (asked, parse) = asked.into_batch();
        let deliver: Deliver<T> = Box::new(move |answered| {
            let mut probes = Ok(Vec::new());
            let misread = Box::new(move || {
                // With the reducer gone there is no one to notice.
                let _ = notices.send(Notice::Misread(number));
            });
            let mut broke = |why| {
                probes = Err(why);
                Err(Unanswered::Malformed.into())
            };
            let outcome = match answered {
                Ok((results, mut by)) => {
                    let made = results.probes();
                    match parse(results, misread, &mut by) {
                        Ok(outcome) => {
                            probes = Ok(made);
                            outcome
                        }
                        Err(why) => broke(why),
                    }
                }
                Err(Halt::Refused) => broke(Malformed::Kind),
                Err(Halt::Unanswered(why)) => Err(why.into()),
                // A request whose work failed in its reader is answered as
                // its reader's end is (Claude, 2026-12-08).
                Err(Halt::Ended) => Err(Unanswered::ReaderEnded.into()),
                Err(Halt::Withdrawn) => withdrawn().map_or_else(|| broke(Malformed::Kind), Err),
            };
            (deliver(outcome), probes)
        });
        Self {
            number,
            asked: asked.map(Question::Steps),
            window,
            owner: owner(deliver),
        }
    }

    /// The watch `number` that `follow` opens on a thing in `window`.
    pub(crate) const fn watch(
        follow: Follow,
        window: Option<NodeWindow>,
        number: RequestNumber,
        watcher: Watcher,
    ) -> Self {
        Self {
            number,
            asked: Ok(Question::Follow(follow)),
            window,
            owner: Owner::Watch(watcher),
        }
    }

    /// Ends it at `now`, for the trace `trace`, before it is asked of any reader.
    pub(crate) fn unasked(self, (trace, now): (TraceId, Time), ending: Ending) -> Ended {
        let out = Out::new(self.owner, now, trace);
        out.end(self.number, ending)
    }

    /// Turns it to the run `run`, whose messages are of `pair` and whose
    /// objects are of `program`, if of one alone, asked at `now` on the trace
    /// `trace`. `limit` makes its time limit, `None` for one that lasts, and is
    /// called only for a request that is to be sent.
    pub(crate) fn to(
        self,
        (run, pair): (PeerGeneration, Pair),
        program: Option<ProcessKey>,
        (trace, now): (TraceId, Time),
        limit: impl FnOnce() -> Option<(Time, Due)>,
    ) -> Turned {
        let number = self.number;
        let mut out = Out::new(self.owner, now, trace);
        let mut unheld = false;
        let asked = self
            .asked
            .map_err(Unsendable::Malformed)
            .and_then(|question| {
                let (ask, taken) = question.to(run, pair);
                unheld = taken.unheld;
                out.names = taken.holds;
                ask.ok_or(Unsendable::Unpaired)
            });
        let named = || out.names.iter().find_map(|object| object.window().cloned());
        // A plain window is read with no call into its application, so
        // no hang check judges it.
        out.window = self
            .window
            .or_else(named)
            .filter(|window| !window.process.is_plain());
        out.program = program.or_else(|| out.names.first()?.program());
        let unsent = match asked {
            Ok(ask) => {
                let deadline;
                (deadline, out.due) = limit().unzip();
                Ok(Unsent {
                    number,
                    deadline,
                    ask,
                    out,
                })
            }
            Err(why) => Err((why, out.end(number, Ending::NotAskable))),
        };
        Turned { unheld, unsent }
    }
}
