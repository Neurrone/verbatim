//! The programs Core serves, and how long a failed one waits to be run again.

use std::collections::BTreeMap;
use std::time::Duration;

use verbatim_protocol::peer::{ProcessRun, Time};

use super::{Integrity, Peer};
use crate::core::NotSend;
use crate::machinery::tickets::{Ticket, after};

/// Core's view of whether a peer is served, changed only in turn, but for
/// the pool's: its failure is counted at its child's exit, in the step, since
/// only the reducer's pool rule reads it (Claude, 2026-12-08).
#[derive(Debug)]
pub struct Serving {
    state: ServingState,
    /// When it was last run.
    since: Time,
    /// Its failures since the count last started again.
    failures: u32,
    /// Its program's integrity level, as Core's shell read it as it last
    /// opened the program for an outpost; `None` for the listener and the
    /// pool, and for a program not yet opened. The program's record, not
    /// its outpost's, holds it, so it outlives an outpost's end and run
    /// again: Windows drops a key Core sends by the program's level, not
    /// by whether its outpost is up (Claude, 2026-12-18).
    level: Option<Integrity>,
    _not_send: NotSend,
}

#[derive(Debug)]
enum ServingState {
    /// It is run.
    Served,
    /// It ended; it is run again once this comes.
    WaitingOut { _until: Ticket },
}

/// How long the second failure's replacement waits, each further one twice
/// as long as the one before.
const FIRST_WAIT: Duration = Duration::from_secs(1);

/// The longest a replacement waits.
const LONGEST_WAIT: Duration = Duration::from_secs(30);

/// How long a peer runs for its failure to count as the first again.
const STAYED_UP: Duration = Duration::from_mins(1);

impl Serving {
    /// Counts the peer's failure at `now`; how long its replacement waits,
    /// nothing after the first.
    fn failed(&mut self, now: Time) -> Duration {
        if now >= after(self.since, STAYED_UP) {
            self.failures = 0;
        }
        self.failures = self.failures.saturating_add(1);
        match self.failures {
            1 => Duration::ZERO,
            failures => {
                let doubled = 2_u32.saturating_pow(failures.saturating_sub(2));
                FIRST_WAIT.saturating_mul(doubled).min(LONGEST_WAIT)
            }
        }
    }
}

/// The peers Core wants run.
#[derive(Debug, Default)]
pub struct Peers {
    serving: BTreeMap<Peer, Serving>,
    _not_send: NotSend,
}

impl Peers {
    /// Whether Core wants the peer run.
    #[must_use]
    pub fn wants(&self, peer: Peer) -> bool {
        self.serving.contains_key(&peer)
    }

    /// Whether Core wants the peer run, and waits out no failure of it.
    pub(in crate::machinery) fn runs(&self, peer: Peer) -> bool {
        let serving = self.serving.get(&peer);
        serving.is_some_and(|serving| matches!(serving.state, ServingState::Served))
    }

    /// The programs whose outposts Core wants run, whether or not it waits
    /// out a failure of one.
    pub(in crate::machinery) fn programs(&self) -> impl Iterator<Item = ProcessRun> {
        let peers = self.serving.keys();
        peers.filter_map(|peer| match peer {
            Peer::Outpost(run) => Some(*run),
            Peer::Listener | Peer::UnassignedOutpost => None,
        })
    }

    /// The peer is run.
    pub(in crate::machinery) fn served(&mut self, peer: Peer, now: Time) {
        let before = self.serving.get(&peer);
        let failures = before.map_or(0, |before| before.failures);
        let level = before.and_then(|before| before.level);
        let serving = Serving {
            state: ServingState::Served,
            since: now,
            failures,
            level,
            _not_send: NotSend::default(),
        };
        self.serving.insert(peer, serving);
    }

    /// The peer's wait is out: it is run again, its failures still counted
    /// from when it was last run. Nothing of its record is read.
    pub(in crate::machinery) fn waited_out(&mut self, peer: Peer) {
        if let Some(serving) = self.serving.get_mut(&peer) {
            serving.state = ServingState::Served;
        }
    }

    /// The program `program` was opened for its outpost, its level read as
    /// `level`.
    pub(in crate::machinery) fn opened(&mut self, program: ProcessRun, level: Integrity) {
        if let Some(serving) = self.serving.get_mut(&Peer::Outpost(program)) {
            serving.level = Some(level);
        }
    }

    /// The level of the program `program` as it was last opened; `None`
    /// until it is opened, and once it is gone.
    pub(in crate::machinery) fn level(&self, program: ProcessRun) -> Option<Integrity> {
        self.serving.get(&Peer::Outpost(program))?.level
    }

    /// This program is gone.
    pub(in crate::machinery) fn gone(&mut self, program: ProcessRun) {
        self.serving.remove(&Peer::Outpost(program));
    }

    /// The peer ended; how long its replacement waits, `None` when Core wants
    /// none run.
    pub(in crate::machinery) fn failed(&mut self, peer: Peer, now: Time) -> Option<Duration> {
        Some(self.serving.get_mut(&peer)?.failed(now))
    }

    /// The peer is run again once `until` comes.
    pub(in crate::machinery) fn wait_out(&mut self, peer: Peer, until: Ticket) {
        if let Some(serving) = self.serving.get_mut(&peer) {
            serving.state = ServingState::WaitingOut { _until: until };
        }
    }
}
