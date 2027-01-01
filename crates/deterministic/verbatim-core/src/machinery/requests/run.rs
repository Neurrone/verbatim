//! The requests out to one run of a reader, and what each message to it says
//! Core holds of its objects.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use verbatim_model::{TraceId, WindowHandle};
use verbatim_protocol::peer::walk::Budget;
use verbatim_protocol::peer::{
    CancelReason, Counted, Handled, HeldObjects, HeldView, Holding, Id, NodeWindow, Outcome,
    PeerGeneration, ProcessKey, RequestHead, RequestNumber, Spent, Time,
};

use super::ending::{Answered, Ended, Ending, Gone};
use super::out::{Awaited, CallPlace, Limit, Out, Owner, Unsent, Watcher};
use super::question::Replied;
use crate::machinery::jobs::tickets::{Due, after};
use crate::machinery::processes::links::Paired;

/// How many objects of one reader Core holds before it is logged: one full
/// read, the one it replaces, and everything else.
fn most_held() -> usize {
    Budget::MAX.get().saturating_mul(3)
}

/// A request out from now on, whose message is to be written at once.
#[must_use = "a request kept as out is written to its reader"]
pub(crate) struct Sent {
    pub(crate) head: RequestHead,
    pub(crate) holds: Holds,
    pub(crate) ask: Paired,
    /// The window it is judged by, which has the shell refuse it when hung.
    pub(crate) window: Option<WindowHandle>,
}

/// What Core holds of a run's objects, as a message tells the run.
#[must_use = "the message says it"]
pub(crate) struct Holds {
    pub(crate) view: HeldView,
    /// The run, the first time that is more than it should have, which is
    /// logged.
    pub(crate) crowded: Option<PeerGeneration>,
}

/// When a run is next asked how it is, by a `Ping`. A time that came is stepped
/// before a message that waits, so a peer can be judged dead while its answer
/// is still unread in its pipe, an accepted limit.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
enum Life {
    /// It was heard from; it is probed once this comes.
    Heard(Due),
    /// It was probed, by this request.
    Probed(RequestNumber),
}

/// One run of a reader, with every request out to it.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct RunRequests {
    out: BTreeMap<RequestNumber, Out>,
    counted: Counted,
    /// The `handled` of the last message sent to it.
    told: Handled,
    life: Life,
    /// The requests withdrawn whose calls may not have returned.
    withdrawn: Vec<(RequestNumber, CallPlace)>,
    /// The requests it is to be told, at the end of the step, that Core no
    /// longer awaits.
    cancels: Vec<(RequestNumber, CancelReason)>,
    /// What Core holds of its objects.
    #[serde(with = "crate::machinery::saved::held_objects")]
    objects: HeldObjects,
    /// Whether it is told at the end of the step what Core holds, whatever its
    /// window: a focus it told had more elements of that control asked for the
    /// keyboard focus than the one Core could hold, and each later one would ask
    /// them again.
    asks_stale: bool,
    /// Whether it was logged that Core holds too many.
    crowded: bool,
}

impl RunRequests {
    /// Those of the run `run`, whose process runs: its first `Ping`, `ping`, the
    /// request `number` made at `now` on the trace `trace`, is out from the
    /// start. The start's own timer ends it, at `up_by`.
    pub(crate) fn of(
        run: PeerGeneration,
        (number, ping): (RequestNumber, Paired),
        up_by: Time,
        (trace, now): (TraceId, Time),
    ) -> (Self, Sent) {
        let mut requests = Self {
            out: BTreeMap::new(),
            counted: Counted::default(),
            told: Handled::NoneYet,
            life: Life::Probed(number),
            withdrawn: Vec::new(),
            cancels: Vec::new(),
            objects: HeldObjects::of(run),
            asks_stale: false,
            crowded: false,
        };
        let head = RequestHead {
            number,
            deadline: Some(up_by),
            trace,
        };
        let out = Out::new(Owner::Ping(run), now, trace);
        let sent = requests.insert(head, ping, out);
        (requests, sent)
    }

    // A request's life.

    /// `unsent` is out from `now` on.
    pub(crate) fn send(&mut self, unsent: Unsent, now: Time) -> Sent {
        let mut out = unsent.out;
        let limit = out.due.take();
        let (deadline, due) = limit.map(|Limit { at, timer }| (at, timer)).unzip();
        out.sent = now;
        let head = RequestHead {
            number: unsent.number,
            deadline,
            trace: out.trace,
        };
        self.insert(head, unsent.ask, out.until(due))
    }

    fn insert(&mut self, head: RequestHead, ask: Paired, out: Out) -> Sent {
        let window = out.judged_by().map(|window| window.handle);
        // The shell may refuse to send one it judges by a window, so that
        // tells the run nothing for certain.
        let holds = match window {
            Some(_) => self.holds(),
            None => self.tell_held(),
        };
        self.out.insert(head.number, out);
        Sent {
            head,
            holds,
            ask,
            window,
        }
    }

    /// Whether the request `number` is out.
    pub(crate) fn has(&self, number: RequestNumber) -> bool {
        self.out.contains_key(&number)
    }

    /// Ends the request `number`, if it is out, as Core says.
    pub(crate) fn end(&mut self, number: RequestNumber, ending: Ending<'_>) -> Option<Ended> {
        let out = self.out.remove(&number)?;
        if let Some(reason) = ending.told() {
            self.cancel(number, &out, reason);
        }
        Some(out.end(number, ending))
    }

    /// Ends the request `number`, if it is out, as the run answered it, having
    /// spent `spent` on it.
    pub(crate) fn answered(
        &mut self,
        number: RequestNumber,
        spent: Spent,
        outcome: Outcome<Replied>,
    ) -> Option<Ended> {
        let out = self.out.remove(&number)?;
        // A program's calls are made one at a time, in order, so those before
        // it have returned. A bare "not there" can come while the call is
        // still stuck.
        if let (Outcome::Result(_), Some(about)) = (&outcome, out.about()) {
            self.withdrawn
                .retain(|(older, of)| *older > number || of.program != about.program);
        }
        let objects = &mut self.objects;
        let answered = Answered {
            objects,
            spent,
            outcome,
        };
        Some(out.end(number, Ending::Answered(answered)))
    }

    /// Drops the request `number`, which nobody awaits; whether it was out.
    pub(crate) fn let_go(&mut self, number: RequestNumber) -> bool {
        let out = self.out.remove(&number);
        if let Some(out) = &out {
            self.cancel(number, out, CancelReason::Withdrawn);
        }
        out.is_some()
    }

    /// Has the run told, at the end of the step, that Core no longer awaits
    /// `out`, the request `number`.
    fn cancel(&mut self, number: RequestNumber, out: &Out, reason: CancelReason) {
        // A follow may be open, and have no call: stopping it then does
        // nothing.
        if let (CancelReason::Withdrawn, Some(about)) = (reason, out.about()) {
            self.withdrawn.push((number, about));
        }
        self.cancels.push((number, reason));
    }

    /// Ends every request out, by number, each as it is taken, as the run
    /// ended.
    pub(crate) fn reader_gone(self, why: Gone) -> impl Iterator<Item = Ended> {
        let out = self.out.into_iter();
        out.map(move |(number, out)| out.end(number, Ending::ReaderGone(why)))
    }

    /// Each request out.
    pub(crate) fn awaited(&self) -> impl Iterator<Item = Awaited<'_>> {
        self.out
            .iter()
            .map(|(number, out)| out.awaited(*number, |due| due))
    }

    // The calls in the way of a newer one.

    /// The program `program` exited: no call about it is stuck any more.
    pub(crate) fn program_gone(&mut self, program: ProcessKey) {
        self.withdrawn.retain(|(_, about)| about.program != program);
    }

    /// Stops the withdrawn requests in the way of one out for `waited` at
    /// `now`, and gives the awaited ones in its way, each with its trace. One
    /// is in the way of a newer one about another window of its program, when
    /// its own is not `in_use`.
    pub(crate) fn in_the_way(
        &mut self,
        in_use: impl Fn(&NodeWindow) -> bool,
        waited: Duration,
        now: Time,
    ) -> Vec<(RequestNumber, TraceId)> {
        let awaited = self.out.iter().filter(|(_, out)| out.judged_by().is_some());
        let awaited =
            awaited.filter_map(|(number, out)| Some((*number, out.trace, out.sent, out.about()?)));
        let awaited: Vec<_> = awaited.collect();
        let in_the_way = |number: RequestNumber, about: &CallPlace| {
            let blocks = |(newer, _, sent, by): &(RequestNumber, TraceId, Time, CallPlace)| {
                *newer > number
                    && after(*sent, waited) <= now
                    && by.program == about.program
                    && by.window.top_level != about.window.top_level
            };
            !in_use(&about.window) && awaited.iter().any(blocks)
        };
        let stopped = self
            .withdrawn
            .extract_if(.., |(number, about)| in_the_way(*number, about));
        let stops = stopped.map(|(number, _)| (number, CancelReason::ForegroundStop));
        self.cancels.extend(stops);
        let left = awaited.iter();
        let left = left.filter(|(number, _, _, about)| in_the_way(*number, about));
        left.map(|(number, trace, ..)| (*number, *trace)).collect()
    }

    // What the run tells, and what it is told.

    /// Counts a message of the run's.
    pub(crate) fn count(&mut self) {
        self.counted.count();
    }

    /// It was heard from: the time its silence, or its `Ping`, was up gives way
    /// to the one `due` makes, given that `Ping`, or `None` while it is next
    /// probed by a timer.
    pub(crate) fn heard(&mut self, due: impl FnOnce(Option<RequestNumber>) -> Due) {
        match &mut self.life {
            Life::Heard(silent) => *silent = due(None),
            Life::Probed(ping) => {
                let due = due(Some(*ping));
                if let Some(out) = self.out.get_mut(ping) {
                    out.due = Some(due);
                }
            }
        }
    }

    /// It is probed by the request `ping`.
    pub(crate) fn probed(&mut self, ping: RequestNumber) {
        self.life = Life::Probed(ping);
    }

    /// It answered its `Ping`, and is probed once `silent` comes.
    pub(crate) fn lives(&mut self, silent: Due) {
        self.life = Life::Heard(silent);
    }

    /// What holds the references of a message of the run's about `program`, if
    /// it says one.
    pub(crate) const fn holding(&mut self, program: Option<ProcessKey>) -> Holding<'_> {
        self.objects.holding(program)
    }

    /// What takes the events of the watch `number`, and what holds their
    /// references, of the program it is about, or else `program`; `None` for a
    /// request that is no watch out.
    pub(crate) fn watch(
        &mut self,
        number: RequestNumber,
        program: ProcessKey,
    ) -> Option<(&Watcher, Holding<'_>)> {
        let out = self.out.get(&number)?;
        let Owner::Watch(watcher) = &out.owner else {
            return None;
        };
        let program = out.program.unwrap_or(program);
        Some((watcher, self.objects.holding(Some(program))))
    }

    /// The ids of its objects Core holds.
    pub(crate) fn ids(&self) -> BTreeSet<Id> {
        self.objects.ids()
    }

    /// Has it told at the end of the step what Core holds, whatever its window.
    pub(crate) const fn asks_stale(&mut self) {
        self.asks_stale = true;
    }

    /// Takes the requests it is to be told that Core no longer awaits.
    pub(crate) fn take_cancels(&mut self) -> Vec<(RequestNumber, CancelReason)> {
        std::mem::take(&mut self.cancels)
    }

    /// Whether it is owed what Core holds: Core stepped a whole `window` of its
    /// messages since it last wrote to it, or it asked elements Core let go of.
    /// A whole window, since that is the simplest rule that leaves no reader
    /// waiting; an earlier one needs a measurement.
    pub(crate) const fn owes_held(&self, window: u64) -> bool {
        self.asks_stale || self.counted.beyond(self.told) >= window
    }

    /// What Core holds of its objects, as a message sure to be sent tells it,
    /// with what Core has stepped.
    pub(crate) fn tell_held(&mut self) -> Holds {
        let holds = self.holds();
        self.told = holds.view.handled;
        self.asks_stale = false;
        holds
    }

    /// The same, in a message that may not be sent.
    fn holds(&mut self) -> Holds {
        self.objects.prune();
        let ids = self.objects.ids();
        let handled = self.counted.through();
        let many = ids.len() > most_held();
        let crowds = many && !std::mem::replace(&mut self.crowded, true);
        Holds {
            view: HeldView { handled, ids },
            crowded: crowds.then(|| self.objects.run()),
        }
    }
}
