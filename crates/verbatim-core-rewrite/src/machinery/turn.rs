//! What a job's change of Core's records may do besides changing them.

use std::ops::{Deref, DerefMut};
use std::time::Duration;

use verbatim_model::peer::{Asks, IdRef, Kind, PeerGeneration, Time, Unanswered};
use verbatim_model::{KeySeq, UtteranceId};

use super::ids::{EntryIds, Named};
use super::links::{AnyOutcome, Peer, Posed};
use super::speech::Speech;
use super::tickets::{Call, Due, Ends, Timed};
use crate::core::Core;
use crate::features::{Job, RecordKey};

/// What a change emits, applied in order once it returns, so a held view
/// sent for it sees every record as the change left it.
pub(crate) enum Emit {
    Say(UtteranceId, Speech),
    Push(Job, EntryIds),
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

    /// The running entry's ids.
    pub(super) fn ids(&mut self) -> Option<&mut EntryIds> {
        self.core.queue.front_mut().map(|front| &mut front.ids)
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

    /// Queues `job`, which holds the ids it names as the running one does.
    pub fn push(&mut self, job: impl Into<Job>) {
        let job = job.into();
        let ids = self.ids().map_or_default(|ids| ids.named_by(&job));
        self.emitted.push(Emit::Push(job, ids));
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
        let none = EntryIds::default();
        let ids = self.core.queue.front().map_or(&none, |front| &front.ids);
        let posed = Posed::new(batch, ids, (number, opens), drops.clone(), |outcome| {
            let outcome: Result<B::Answer, Unanswered> = outcome;
            let outcome: AnyOutcome = Box::new(outcome);
            outcome
        });
        let names = posed.table.values().flatten();
        let names = names.map(|(of, minted)| (*of, minted.id));
        let call = Call::new(posed.number, names.collect(), drops);
        self.emitted.push(Emit::Call(peer, key, ends, posed));
        call
    }

    /// Passes the held key `key` to the program, with every key behind it
    /// up to the next held one.
    pub fn pass(&mut self, key: KeySeq) {
        self.emitted.push(Emit::Pass(key));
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

    /// Moves an id the job holds into a record's keeping; `None` when the
    /// job let go of the answer that brought it.
    #[must_use]
    #[expect(clippy::needless_pass_by_value, reason = "the job gives the id up")]
    pub fn name<K: Kind>(&mut self, held: IdRef<K>) -> Option<Named<K>> {
        self.ids()?.name(held.place())
    }

    /// Holds for the job an id a record names, `named` finding it.
    pub fn hold<K: Kind>(
        &mut self,
        named: impl FnOnce(&Core) -> Option<&Named<K>>,
    ) -> Option<IdRef<K>> {
        let number = self.core.mint();
        let mut ids = std::mem::take(self.ids()?);
        let held = named(self.core).map(|named| ids.hold(named, number));
        *self.ids()? = ids;
        held
    }
}

/// The time `delay` after `now`.
pub(crate) fn after(now: Time, delay: Duration) -> Time {
    Time(
        now.0
            .saturating_add(u64::try_from(delay.as_micros()).unwrap_or(u64::MAX)),
    )
}

/// What the ending of an entry that never ran may do: pass its held key.
#[derive(Debug)]
pub struct EndCx<'a> {
    pub(super) passed: &'a mut Vec<KeySeq>,
}

impl EndCx<'_> {
    /// Passes the held key `key`, in press order.
    pub fn pass(&mut self, key: KeySeq) {
        self.passed.push(key);
    }
}
