//! The programs Core serves, and how long a failed one waits to be run again.

use std::collections::BTreeMap;
use std::time::Duration;

use verbatim_protocol::peer::{ProcessRun, Time};

use super::{Integrity, Peer};
use crate::core::NotSend;
use crate::machinery::jobs::tickets::{Ticket, after};

/// Core's view of whether a peer is served, changed only in turn, but for
/// the pool's: its failure is counted at its child's exit, in the step, since
/// only the reducer's pool rule reads it (Claude, 2026-12-08).
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct Serving {
    state: ServingState,
    /// When it was last run.
    since: Time,
    /// Its failures since the count last started again.
    failures: u32,
    _not_send: NotSend,
}

/// A program Core serves with an outpost: its outpost's record, and the
/// program's integrity level, as Core's shell read it as it last opened the
/// program for an outpost, `None` until then. The program's record, not
/// its outpost's, holds the level, so it outlives an outpost's end and run
/// again: Windows drops a key Core sends by the program's level, not by
/// whether its outpost is up (Claude, 2026-12-18). Only a program has one,
/// so the listener's and the pool's records cannot hold a level.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
struct Program {
    serving: Serving,
    level: Option<Integrity>,
}

#[derive(Debug, serde::Serialize, serde::Deserialize)]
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
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Peers {
    listener: Option<Serving>,
    pool: Option<Serving>,
    #[serde(with = "crate::machinery::saved::pairs")]
    programs: BTreeMap<ProcessRun, Program>,
    _not_send: NotSend,
}

impl Peers {
    /// The peer's record, if Core wants it run.
    fn get(&self, peer: Peer) -> Option<&Serving> {
        match peer {
            Peer::Listener => self.listener.as_ref(),
            Peer::UnassignedOutpost => self.pool.as_ref(),
            Peer::Outpost(run) => self.programs.get(&run).map(|program| &program.serving),
        }
    }

    /// The peer's record, to change, if Core wants it run.
    fn get_mut(&mut self, peer: Peer) -> Option<&mut Serving> {
        match peer {
            Peer::Listener => self.listener.as_mut(),
            Peer::UnassignedOutpost => self.pool.as_mut(),
            Peer::Outpost(run) => self
                .programs
                .get_mut(&run)
                .map(|program| &mut program.serving),
        }
    }

    /// Whether Core wants the peer run.
    #[must_use]
    pub fn wants(&self, peer: Peer) -> bool {
        self.get(peer).is_some()
    }

    /// Whether Core wants the peer run, and waits out no failure of it.
    pub(in crate::machinery) fn runs(&self, peer: Peer) -> bool {
        let serving = self.get(peer);
        serving.is_some_and(|serving| matches!(serving.state, ServingState::Served))
    }

    /// Whether the peer has ended since Core first ran it, so that the one run
    /// now replaced another. A count that starts again starts at one.
    pub(in crate::machinery) fn has_failed(&self, peer: Peer) -> bool {
        self.get(peer).is_some_and(|serving| serving.failures > 0)
    }

    /// The programs whose outposts Core wants run, whether or not it waits
    /// out a failure of one.
    pub(in crate::machinery) fn programs(&self) -> impl Iterator<Item = ProcessRun> {
        self.programs.keys().copied()
    }

    /// The peer is run.
    pub(in crate::machinery) fn served(&mut self, peer: Peer, now: Time) {
        let failures = self.get(peer).map_or(0, |before| before.failures);
        let serving = Serving {
            state: ServingState::Served,
            since: now,
            failures,
            _not_send: NotSend::default(),
        };
        match peer {
            Peer::Listener => self.listener = Some(serving),
            Peer::UnassignedOutpost => self.pool = Some(serving),
            Peer::Outpost(run) => {
                let level = self.level(run);
                self.programs.insert(run, Program { serving, level });
            }
        }
    }

    /// The peer's wait is out: it is run again, its failures still counted
    /// from when it was last run. Nothing of its record is read.
    pub(in crate::machinery) fn waited_out(&mut self, peer: Peer) {
        if let Some(serving) = self.get_mut(peer) {
            serving.state = ServingState::Served;
        }
    }

    /// The program `program` was opened for its outpost, its level read as
    /// `level`.
    pub(in crate::machinery) fn opened(&mut self, program: ProcessRun, level: Integrity) {
        if let Some(record) = self.programs.get_mut(&program) {
            record.level = Some(level);
        }
    }

    /// The level of the program `program` as it was last opened; `None`
    /// until it is opened, and once it is gone.
    pub(in crate::machinery) fn level(&self, program: ProcessRun) -> Option<Integrity> {
        self.programs.get(&program)?.level
    }

    /// This program is gone.
    pub(in crate::machinery) fn gone(&mut self, program: ProcessRun) {
        self.programs.remove(&program);
    }

    /// The peer ended; how long its replacement waits, `None` when Core wants
    /// none run.
    pub(in crate::machinery) fn failed(&mut self, peer: Peer, now: Time) -> Option<Duration> {
        Some(self.get_mut(peer)?.failed(now))
    }

    /// The peer is run again once `until` comes.
    pub(in crate::machinery) fn wait_out(&mut self, peer: Peer, until: Ticket) {
        if let Some(serving) = self.get_mut(peer) {
            serving.state = ServingState::WaitingOut { _until: until };
        }
    }
}
