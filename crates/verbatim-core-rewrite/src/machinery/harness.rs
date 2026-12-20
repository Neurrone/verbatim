//! What the control plane asks of the reducer: whether Core is idle, for
//! the end-to-end harness, and its quit.
//!
//! Idle is read from the reducer's records at the end of every step in
//! which a waiter exists, never from a copy: the highest numbered key Core
//! has taken; a round of `Barrier`s to the readers up, begun once Core's
//! own work is done, which shows every message a reader sent before it has
//! been stepped; and Core's queue, requests, timers, children and
//! utterances.

use crate::core::NotSend;
use std::collections::BTreeMap;
use std::fmt;
use std::time::Duration;

use verbatim_model::{HANDLING_DEADLINE, Pid};
use verbatim_protocol::peer::{ListenerAsk, OutpostAsk, PeerGeneration, RequestNumber};

use super::dump::DumpAnswer;
use super::links::{Owner, Pair, Paired};
use super::reducer::{Effect, Shared};
use super::tickets::{Due, Timed, after};

/// The number the harness puts on a key it injects, which the keyboard
/// hook reads back once Core has the key: they start at 1 and only grow
/// within a run.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
pub struct HarnessNumber(u64);

impl HarnessNumber {
    /// The number `number`, as the hook read it back.
    #[must_use]
    pub const fn new(number: u64) -> Self {
        Self(number)
    }

    /// The number.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

/// How a reply was answered.
#[derive(Debug, PartialEq, Eq)]
pub enum Answered<T> {
    /// With this value.
    Given(T),
    /// Not at all: its holder dropped it.
    Abandoned,
}

/// The one way to answer a control request: answered once
/// ([`Reply::answer`]), or, dropped unanswered, answered
/// [`Answered::Abandoned`]. Its answer is a call that posts, made on the
/// thread that answers or drops it.
pub struct Reply<T> {
    send: Option<Box<dyn FnOnce(Answered<T>) + Send>>,
}

impl<T> Reply<T> {
    /// A reply that `send` answers.
    pub fn new(send: impl FnOnce(Answered<T>) + Send + 'static) -> Self {
        Self {
            send: Some(Box::new(send)),
        }
    }

    /// Answers it with `value`.
    pub fn answer(mut self, value: T) {
        if let Some(send) = self.send.take() {
            send(Answered::Given(value));
        }
    }
}

impl<T> Drop for Reply<T> {
    fn drop(&mut self) {
        if let Some(send) = self.send.take() {
            send(Answered::Abandoned);
        }
    }
}

impl<T> fmt::Debug for Reply<T> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("Reply")
    }
}

/// Whether Core is idle, as an `AwaitIdle` is answered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Idleness {
    /// It is.
    Idle,
    /// It was not by the request's deadline, or a reader did not answer
    /// whether it is idle in time: what was outstanding.
    NotIdle(Outstanding),
}

/// What was outstanding, taken apart in the order [`Outstanding`] declares
/// its fields.
pub type OutstandingParts = (
    Option<HarnessNumber>,
    Option<HarnessNumber>,
    Vec<Pid>,
    usize,
    Option<&'static str>,
    usize,
    usize,
    usize,
    usize,
);

/// What kept Core from being idle, read from its records as it answered.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Outstanding {
    /// The numbered key the request waited for, if any.
    awaited_input: Option<HarnessNumber>,
    /// The highest numbered key Core had taken, if any.
    handled_input: Option<HarnessNumber>,
    /// The readers asked whether they are idle that had not answered.
    unanswered: Vec<Pid>,
    /// The queue's entries: its front, its paused jobs and those waiting.
    queue: usize,
    /// The job of the front entry, if any.
    front: Option<&'static str>,
    /// The requests out that are work: not a watch, a ping or a barrier.
    requests: usize,
    /// The children starting or ending.
    unsettled: usize,
    /// The utterances Core records that have not ended.
    utterances: usize,
    /// The timers of a job or a held key.
    dues: usize,
}

impl Outstanding {
    /// One with each field set, each to a value no other field has, for a
    /// test of where each field goes.
    #[cfg(any(test, feature = "sim"))]
    #[must_use]
    pub fn fixture() -> Self {
        Self {
            awaited_input: Some(HarnessNumber(1)),
            handled_input: Some(HarnessNumber(2)),
            unanswered: vec![Pid::of::<3>()],
            queue: 4,
            front: Some("five"),
            requests: 6,
            unsettled: 7,
            utterances: 8,
            dues: 9,
        }
    }

    /// Its fields, taken apart in the order they are declared. Each field is named, so that a field added does not compile until
    /// the shell writes it to the control protocol.
    #[must_use]
    pub fn into_parts(self) -> OutstandingParts {
        let Self {
            awaited_input,
            handled_input,
            unanswered,
            queue,
            front,
            requests,
            unsettled,
            utterances,
            dues,
        } = self;
        (
            awaited_input,
            handled_input,
            unanswered,
            queue,
            front,
            requests,
            unsettled,
            utterances,
            dues,
        )
    }

    /// The numbered key the request waited for, if any.
    #[must_use]
    pub const fn awaited_input(&self) -> Option<HarnessNumber> {
        self.awaited_input
    }

    /// The highest numbered key Core had taken, if any.
    #[must_use]
    pub const fn handled_input(&self) -> Option<HarnessNumber> {
        self.handled_input
    }

    /// The readers asked whether they are idle that had not answered.
    #[must_use]
    pub fn unanswered(&self) -> &[Pid] {
        &self.unanswered
    }

    /// The queue's entries: its front, its paused jobs and those waiting.
    #[must_use]
    pub const fn queue(&self) -> usize {
        self.queue
    }

    /// The job of the front entry, if any.
    #[must_use]
    pub const fn front(&self) -> Option<&'static str> {
        self.front
    }

    /// The requests out that are work.
    #[must_use]
    pub const fn requests(&self) -> usize {
        self.requests
    }

    /// The children starting or ending.
    #[must_use]
    pub const fn unsettled(&self) -> usize {
        self.unsettled
    }

    /// The utterances Core records that have not ended.
    #[must_use]
    pub const fn utterances(&self) -> usize {
        self.utterances
    }

    /// The timers of a job or a held key.
    #[must_use]
    pub const fn dues(&self) -> usize {
        self.dues
    }
}

/// A control request the reducer steps.
#[derive(Debug)]
pub enum ControlInput {
    /// Answer once Core is idle, `after` the numbered key when given, or
    /// at the latest `within` on Core's clock.
    AwaitIdle {
        /// The numbered key to wait for, if any.
        after: Option<HarnessNumber>,
        /// How long to wait.
        within: Duration,
        /// The answer.
        reply: Reply<Idleness>,
    },
    /// Dump the tree of the committed focus's top-level window, with each
    /// node's location when `locations`.
    DumpTree {
        /// Whether each node's location is read.
        locations: bool,
        /// The answer.
        reply: Reply<DumpAnswer>,
    },
}

/// An answer the shell gives as it applies the effect.
#[derive(Debug)]
pub struct Answer(Given);

#[derive(Debug)]
enum Given {
    Idleness(Reply<Idleness>, Idleness),
    Dump(Reply<DumpAnswer>, DumpAnswer),
}

impl Answer {
    /// A tree dump's answer.
    pub(super) const fn dump(reply: Reply<DumpAnswer>, dump: DumpAnswer) -> Self {
        Self(Given::Dump(reply, dump))
    }

    /// Gives it.
    pub fn give(self) {
        match self.0 {
            Given::Idleness(reply, idleness) => reply.answer(idleness),
            Given::Dump(reply, dump) => reply.answer(dump),
        }
    }

    /// What it answers, for a log.
    #[must_use]
    pub fn shown(&self) -> String {
        match &self.0 {
            Given::Idleness(_, idleness) => format!("{idleness:?}"),
            Given::Dump(_, dump) => format!("{dump:?}"),
        }
    }
}

/// An `Idle` answer, which the shell gives once speech has taken in every
/// utterance Core said before it.
#[derive(Debug)]
pub struct IdleAnswer(Reply<Idleness>);

impl IdleAnswer {
    /// Gives it.
    pub fn give(self) {
        self.0.answer(Idleness::Idle);
    }
}

/// The reducer's records of the harness's requests.
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Harness {
    /// The highest numbered key Core has taken; `None` before the first.
    handled: Option<HarnessNumber>,
    /// Keyed by the number minted at each one's arrival, answered in that
    /// order.
    #[serde(with = "waiters")]
    waiters: BTreeMap<RequestNumber, Waiter>,
    round: Round,
    _not_send: NotSend,
}

#[derive(Debug)]
struct Waiter {
    after: Option<HarnessNumber>,
    /// Its timer, held for its drop, which cancels it.
    due: Due,
    reply: Reply<Idleness>,
}

/// The idle waiters, each saved with its key and its due time, and its
/// reply restored by its request number from the replay's answer sink
/// ([`saved::answer`](super::saved::answer)).
mod waiters {
    use std::collections::BTreeMap;

    use serde::{Deserialize, Deserializer, Serializer};
    use verbatim_protocol::peer::RequestNumber;

    use super::{HarnessNumber, Waiter};
    use crate::machinery::saved;
    use crate::machinery::tickets::Due;

    pub(super) fn serialize<S: Serializer>(
        waiters: &BTreeMap<RequestNumber, Waiter>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let each = waiters
            .iter()
            .map(|(number, waiter)| (number, waiter.after, &waiter.due));
        serializer.collect_seq(each)
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<BTreeMap<RequestNumber, Waiter>, D::Error> {
        let saved = Vec::<(RequestNumber, Option<HarnessNumber>, Due)>::deserialize(deserializer)?;
        saved
            .into_iter()
            .map(|(number, after, due)| {
                let reply = saved::answer(number)?;
                Ok((number, Waiter { after, due, reply }))
            })
            .collect()
    }
}

impl Waiter {
    fn takes(&self, handled: Option<HarnessNumber>) -> bool {
        self.after.is_none_or(|after| handled >= Some(after))
    }
}

/// A round of `Barrier`s, by the numbers it minted.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum Round {
    #[default]
    None,
    /// Asking: the first and the last number the round minted, one for each
    /// `Barrier`, which follow one another.
    Asking {
        from: RequestNumber,
        last: RequestNumber,
    },
}

impl Shared {
    /// The harness's key numbered `number` reached Core, after every
    /// transition of its stroke.
    pub(super) fn harness_key(&mut self, number: HarnessNumber) {
        self.core.harness.handled = self.core.harness.handled.max(Some(number));
    }

    pub(super) fn control(&mut self, input: ControlInput) {
        match input {
            ControlInput::AwaitIdle {
                after: awaited,
                within,
                reply,
            } => {
                let key = self.core.mint();
                let at = after(self.core.now, within);
                let due = self.core.timers.at(at, Timed::Idle(key));
                let waiter = Waiter {
                    after: awaited,
                    due,
                    reply,
                };
                self.core.harness.waiters.insert(key, waiter);
            }
            ControlInput::DumpTree { locations, reply } => self.dump_tree(locations, reply),
        }
    }

    /// A waiter's time ran out.
    pub(super) fn idle_due(&mut self, key: RequestNumber) {
        if let Some(waiter) = self.core.harness.waiters.remove(&key) {
            let outstanding = self.outstanding(waiter.after);
            self.answer(waiter, Idleness::NotIdle(outstanding));
        }
    }

    /// The `Barrier` asked of `reader` ended, answered when `answered`
    /// (idle, or its reader's end); any other ending gives the round up,
    /// failing the waiters it was for.
    pub(super) fn barrier_ended(&mut self, reader: PeerGeneration, answered: bool) {
        if answered {
            return;
        }
        let Round::Asking { from, .. } = self.core.harness.round else {
            return;
        };
        self.core.harness.round = Round::None;
        let pid = self.core.links.pid_of(reader);
        let failed: Vec<RequestNumber> = self
            .core
            .harness
            .waiters
            .range(..from)
            .map(|(key, _)| *key)
            .collect();
        for key in failed {
            let Some(waiter) = self.core.harness.waiters.remove(&key) else {
                continue;
            };
            let mut outstanding = self.outstanding(waiter.after);
            outstanding.unanswered.extend(pid);
            self.answer(waiter, Idleness::NotIdle(outstanding));
        }
    }

    /// The idle rules, at the end of every step.
    pub(super) fn idle_rules(&mut self) {
        let barriers = self.barriers_out();
        if let (Round::Asking { from, last }, true) = (self.core.harness.round, barriers.is_empty())
        {
            self.core.harness.round = Round::None;
            if self.quiet() && self.core.last_minted() == last {
                let handled = self.core.harness.handled;
                let idle: Vec<RequestNumber> = self
                    .core
                    .harness
                    .waiters
                    .range(..from)
                    .filter(|(_, waiter)| waiter.takes(handled))
                    .map(|(key, _)| *key)
                    .collect();
                for key in idle {
                    if let Some(waiter) = self.core.harness.waiters.remove(&key) {
                        self.answer(waiter, Idleness::Idle);
                    }
                }
            }
        }
        let handled = self.core.harness.handled;
        let wanted = self
            .core
            .harness
            .waiters
            .values()
            .any(|waiter| waiter.takes(handled));
        if self.core.harness.round == Round::None && barriers.is_empty() && wanted && self.quiet() {
            self.ask_barriers();
        }
    }

    /// Asks the listener and each assigned outpost up whether it is idle;
    /// with none to ask, answers at once every waiter that takes the keys
    /// handled.
    fn ask_barriers(&mut self) {
        let readers: Vec<(PeerGeneration, Paired)> = self
            .core
            .links
            .all_up()
            .map(|(generation, _)| generation)
            .collect::<Vec<_>>()
            .into_iter()
            .filter_map(|generation| match self.core.links.pair(generation)? {
                Pair::Listener => Some((generation, Paired::Listener(ListenerAsk::Barrier))),
                Pair::Assigned => Some((generation, Paired::Assigned(OutpostAsk::Barrier))),
                Pair::Unassigned => None,
            })
            .collect();
        if readers.is_empty() {
            let handled = self.core.harness.handled;
            let idle: Vec<RequestNumber> = self
                .core
                .harness
                .waiters
                .iter()
                .filter(|(_, waiter)| waiter.takes(handled))
                .map(|(key, _)| *key)
                .collect();
            for key in idle {
                if let Some(waiter) = self.core.harness.waiters.remove(&key) {
                    self.answer(waiter, Idleness::Idle);
                }
            }
            return;
        }
        let at = after(self.core.now, HANDLING_DEADLINE);
        let mut numbers = readers.into_iter().map(|(generation, ask)| {
            self.post_own(generation, ask, Owner::Barrier(generation), Some(at))
        });
        let Some(from) = numbers.next() else {
            return;
        };
        let last = numbers.last().unwrap_or(from);
        self.core.harness.round = Round::Asking { from, last };
    }

    /// The `Barrier`s out, by their readers.
    fn barriers_out(&self) -> Vec<PeerGeneration> {
        let requests = self.core.links.requests();
        requests
            .into_iter()
            .filter_map(|(_, out)| match out.owner {
                Owner::Barrier(reader) => Some(reader),
                Owner::Front(..)
                | Owner::Call(_)
                | Owner::Watch(_)
                | Owner::Ping(_)
                | Owner::Registration(_)
                | Owner::Control(_) => None,
            })
            .collect()
    }

    /// Whether Core's own work is done: its queue empty, no request out that
    /// is work, no job's or held key's timer, no child starting or ending,
    /// and every utterance it records ended.
    fn quiet(&self) -> bool {
        let outstanding = self.outstanding(None);
        outstanding.queue == 0
            && outstanding.requests == 0
            && outstanding.dues == 0
            && outstanding.unsettled == 0
            && outstanding.utterances == 0
    }

    /// What is outstanding, for a waiter of `awaited`.
    fn outstanding(&self, awaited: Option<HarnessNumber>) -> Outstanding {
        let core = &self.core;
        let front = self.jobs.front();
        let requests = core.links.requests();
        let unanswered = requests.iter().filter_map(|(_, out)| match out.owner {
            Owner::Barrier(reader) => Some(reader),
            Owner::Front(..)
            | Owner::Call(_)
            | Owner::Watch(_)
            | Owner::Ping(_)
            | Owner::Registration(_)
            | Owner::Control(_) => None,
        });
        Outstanding {
            awaited_input: awaited,
            handled_input: self.core.harness.handled,
            unanswered: unanswered
                .filter_map(|reader| core.links.pid_of(reader))
                .collect(),
            queue: usize::from(front.is_some())
                .saturating_add(self.jobs.paused().len())
                .saturating_add(self.jobs.len(&core.queue)),
            front: front
                .and_then(super::queue::Front::point)
                .map(|point| point.job()),
            requests: requests.iter().filter(|(_, out)| out.is_work()).count(),
            unsettled: core.links.unsettled(),
            utterances: core.utterances.awaited(),
            dues: core.timers.work(),
        }
    }

    fn answer(&mut self, waiter: Waiter, idleness: Idleness) {
        let Waiter { reply, .. } = waiter;
        self.effects.push(match idleness {
            Idleness::Idle => Effect::AnswerAfterSpeech(IdleAnswer(reply)),
            idleness @ Idleness::NotIdle(_) => {
                Effect::Answer(Answer(Given::Idleness(reply, idleness)))
            }
        });
    }
}
