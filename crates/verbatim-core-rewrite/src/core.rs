//! Core's state: one root, whose records only the running job changes, and
//! the driver's own, which the driver changes as things arrive.

use std::marker::PhantomData;
use std::num::NonZeroU64;

use verbatim_model::peer::{RequestNumber, Time};

use crate::features::Features;
use crate::machinery::keys::KeyLine;
use crate::machinery::links::{Links, Peers};
use crate::machinery::queue::Queue;
use crate::machinery::speech::Utterances;
use crate::machinery::tickets::{Awaited, Ticket, Timers};

/// Makes the type that holds it one a job cannot take out of Core's records.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct NotSend(PhantomData<*const ()>);

/// Core's records.
#[derive(Debug)]
pub struct Core {
    pub(crate) peers: Peers,
    /// The features' records.
    pub features: Features,
    // The driver's own.
    pub(crate) queue: Queue,
    pub(crate) keys: KeyLine,
    pub(crate) links: Links,
    pub(crate) timers: Timers,
    pub(crate) utterances: Utterances,
    pub(crate) now: Time,
    last_request: NonZeroU64,
    _not_send: NotSend,
}

impl Core {
    pub(crate) fn new(now: Time, timers: Timers) -> Self {
        Self {
            peers: Peers::default(),
            features: Features::default(),
            queue: Queue::default(),
            keys: KeyLine::default(),
            links: Links::default(),
            timers,
            utterances: Utterances::default(),
            now,
            last_request: NonZeroU64::MIN,
            _not_send: NotSend::default(),
        }
    }

    /// A new request's number.
    pub(crate) fn mint(&mut self) -> RequestNumber {
        self.last_request = self.last_request.saturating_add(1);
        RequestNumber(self.last_request)
    }

    /// The time of the step being taken.
    #[must_use]
    pub const fn now(&self) -> Time {
        self.now
    }

    /// Whether more is to come of what `ticket` stands for, or a job of its
    /// waits in the queue. It does not tell whether one runs.
    #[must_use]
    pub fn is_waiting(&self, ticket: &Ticket) -> bool {
        let comes = match ticket.of() {
            Awaited::Request(number) => self.links.awaits(number),
            Awaited::Timer(timer) => self.timers.awaits(timer),
            Awaited::Utterance(utterance) => self.utterances.awaits(utterance),
        };
        comes || self.queue.holds(ticket.of())
    }

    /// Which peers Core wants run.
    #[must_use]
    pub const fn peers(&self) -> &Peers {
        &self.peers
    }

    /// What became of the running job's key, `None` if the hook held none. Only
    /// a test or the simulator asks: a job learns it as it sends the key.
    #[cfg(any(test, feature = "sim"))]
    #[must_use]
    pub fn key_state(&self) -> Option<crate::KeyState> {
        Some(self.keys.state(self.queue.key()?))
    }

    /// The keys not yet sent to the program, as [`Core::key_state`].
    #[cfg(any(test, feature = "sim"))]
    #[must_use]
    pub const fn keys(&self) -> &KeyLine {
        &self.keys
    }
}
