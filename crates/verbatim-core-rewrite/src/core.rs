//! Core's state: one root, whose records only the running job changes, and
//! the driver's own, which the driver changes as things arrive.

use std::num::NonZeroU64;

use verbatim_model::peer::{RequestNumber, Time};
use verbatim_names_ids::NamesIds;

use crate::features::Features;
use crate::machinery::ids::NotSend;
use crate::machinery::keys::KeyLine;
use crate::machinery::links::{Links, Peers};
use crate::machinery::queue::{Queue, QueueView};
use crate::machinery::speech::Utterances;
use crate::machinery::tickets::Timers;

/// Core's records.
#[derive(Debug, NamesIds)]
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
    /// The time of the step being taken.
    pub(crate) now: Time,
    last_request: NonZeroU64,
    not_send: NotSend,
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
            not_send: NotSend::default(),
        }
    }

    /// A new request's number.
    pub(crate) fn mint(&mut self) -> RequestNumber {
        self.last_request = self.last_request.saturating_add(1);
        RequestNumber(self.last_request)
    }

    /// Which peers Core wants run.
    #[must_use]
    pub const fn peers(&self) -> &Peers {
        &self.peers
    }

    /// The keys not yet sent to the program.
    #[must_use]
    pub const fn keys(&self) -> &KeyLine {
        &self.keys
    }

    /// The waiting line.
    #[must_use]
    pub const fn queue_view(&self) -> QueueView<'_> {
        self.queue.view(self.now)
    }
}
