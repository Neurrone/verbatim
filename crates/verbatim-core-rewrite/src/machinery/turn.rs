//! What a job's change of Core's records may do besides changing them.

use std::ops::{Deref, DerefMut};
use std::time::Duration;

use verbatim_model::peer::{Asks, PeerGeneration, Time, Unanswered};
use verbatim_model::{KeySeq, UtteranceId};

use super::links::{AnyOutcome, Peer, Posed};
use super::speech::Speech;
use super::tickets::{Call, Due, Ends, Timed};
use crate::core::Core;
use crate::features::{Job, RecordKey};

/// What a change emits, applied in order once it returns, so a held view
/// sent for it sees every record as the change left it.
pub(crate) enum Emit {
    Say(UtteranceId, Speech),
    Push(Job),
    Call(Peer, RecordKey, Ends, Posed<AnyOutcome>),
    Serve(Peer, PeerGeneration),
    Unserve(Peer),
    Pass(KeySeq),
}

/// Core's records in a job's turn, with what the job may emit.
pub struct Turn<'a> {
    core: &'a mut Core,
    pub(super) emitted: Vec<Emit>,
}

impl Deref for Turn<'_> {
    type Target = Core;

    fn deref(&self) -> &Core {
        self.core
    }
}

impl DerefMut for Turn<'_> {
    fn deref_mut(&mut self) -> &mut Core {
        self.core
    }
}

impl std::fmt::Debug for Turn<'_> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.core.fmt(formatter)
    }
}

impl<'a> Turn<'a> {
    pub(super) const fn new(core: &'a mut Core) -> Self {
        Self {
            core,
            emitted: Vec::new(),
        }
    }

    /// The step's time.
    #[must_use]
    pub const fn now(&self) -> Time {
        self.core.now
    }

    /// Speaks.
    pub fn say(&mut self, speech: impl Into<Speech>) -> UtteranceId {
        let utterance = self.core.utterances.mint(None);
        self.emitted.push(Emit::Say(utterance, speech.into()));
        utterance
    }

    /// Speaks, waking the record `key` at the utterance's marks and ending.
    pub fn say_for(&mut self, key: RecordKey, speech: impl Into<Speech>) -> UtteranceId {
        let utterance = self.core.utterances.mint(Some(key));
        self.emitted.push(Emit::Say(utterance, speech.into()));
        utterance
    }

    /// Queues `job`.
    pub fn push(&mut self, job: impl Into<Job>) {
        self.emitted.push(Emit::Push(job.into()));
    }

    /// A time `delay` from now, at which the record `key` is woken.
    pub fn due_in(&mut self, delay: Duration, key: RecordKey) -> Due {
        let at = after(self.core.now, delay);
        self.core.timers.at(at, Timed::Record(key))
    }

    /// Asks `peer` for the record `key`, which is woken with the outcome
    /// while it holds the call.
    pub fn call<B: Asks + 'static>(
        &mut self,
        peer: Peer,
        batch: B,
        key: RecordKey,
        ends: Ends,
    ) -> Call<B::Answer> {
        let number = self.core.mint();
        let opens = self.core.mint();
        let drops = self.core.timers.drops();
        let posed = Posed::new(batch, (number, opens), drops.clone(), |outcome| {
            let outcome: Result<B::Answer, Unanswered> = outcome;
            let outcome: AnyOutcome = Box::new(outcome);
            outcome
        });
        let call = Call::new(posed.number, drops);
        self.emitted.push(Emit::Call(peer, key, ends, posed));
        call
    }

    /// Sends the program the running job's key, if the hook held it, ahead of
    /// what this change asks next, with every key ahead of it and those behind
    /// it up to the next held one. A key its job does not pass goes as the job
    /// ends.
    pub fn pass(&mut self) {
        let key = self.core.queue.key();
        self.emitted.extend(key.map(Emit::Pass));
    }

    /// Has the supervisor run `peer`, unless Core wants it run already.
    pub fn serve(&mut self, peer: Peer) {
        if !self.core.peers.wants(peer) {
            self.start(peer);
        }
    }

    /// Has the supervisor run `peer` anew.
    pub(super) fn start(&mut self, peer: Peer) {
        let now = self.core.now;
        let generation = PeerGeneration(self.core.mint());
        self.core.peers.served(peer, generation, now);
        self.emitted.push(Emit::Serve(peer, generation));
    }

    /// Ends `peer`, whose owner is gone.
    pub(crate) fn unserve(&mut self, peer: Peer) {
        self.core.peers.gone(peer);
        self.emitted.push(Emit::Unserve(peer));
    }
}

/// The time `delay` after `now`.
pub(crate) fn after(now: Time, delay: Duration) -> Time {
    Time(
        now.0
            .saturating_add(u64::try_from(delay.as_micros()).unwrap_or(u64::MAX)),
    )
}
