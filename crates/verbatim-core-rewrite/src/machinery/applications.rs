//! The applications Core knows of: one record per program the listener
//! told of, by its key, made and dropped in turn (`docs/porting/state.md`,
//! "Core: `Application`, one per process"; `docs/design/protocol.md`, change
//! 19).

use std::collections::BTreeSet;

use verbatim_protocol::peer::{EventKind, NonEmpty, ProcessKey};

use super::cx::Cx;
use super::queue::{Entry, Running};
use super::reducer::Shared;
use super::started::StartedPlace;
use crate::core::NotSend;

/// Core's record of each application, by its program's key.
#[derive(Debug, Default)]
pub(crate) struct Applications {
    by_key: BTreeSet<ProcessKey>,
    _not_send: NotSend,
}

impl Applications {
    #[cfg(test)]
    pub(crate) fn records(&self) -> Vec<String> {
        let records = self.by_key.iter();
        records
            .map(|key| match key {
                ProcessKey::Run(run) => format!("{} created {}", run.pid.get(), run.created),
                ProcessKey::Unopenable(pid) => format!("{} unopenable", pid.get()),
            })
            .collect()
    }
}

/// What the listener told of a program, run in turn so that the record is
/// made and dropped in order with the jobs that read it.
#[derive(Clone, Copy, Debug)]
pub struct Job(pub(super) Told);

/// The same, as the reducer writes it.
#[derive(Clone, Copy, Debug)]
pub(super) enum Told {
    /// The program runs: its record is made unless it is held, and an
    /// opened run is watched. A record of its id as unopenable ends, as its
    /// exit is never told and an id names one process at once
    /// (`docs/design/protocol.md`, change 4).
    Started(ProcessKey),
    /// It exited: its record is dropped.
    Exited(ProcessKey),
}

impl From<Job> for crate::features::Job {
    fn from(job: Job) -> Self {
        Self::Applications(job)
    }
}

impl Entry for Job {
    fn name(&self) -> &'static str {
        "applications"
    }

    fn about(&self) -> (Option<EventKind>, StartedPlace) {
        let (Told::Started(key) | Told::Exited(key)) = self.0;
        (None, StartedPlace::Program(key))
    }

    fn run(self, cx: Cx) -> Running {
        Box::pin(async move {
            cx.with(true, move |shared| match self.0 {
                Told::Started(key) => shared.started(key),
                Told::Exited(key) => {
                    shared.core.applications.by_key.remove(&key);
                }
            });
            Ok(())
        })
    }
}

impl Shared {
    /// The program `key` runs: its record is made unless it is held, and an
    /// opened run is watched. A record of its id as unopenable ends, as its
    /// exit is never told and an id names one process at once
    /// (`docs/design/protocol.md`, change 4).
    fn started(&mut self, key: ProcessKey) {
        let records = &mut self.core.applications;
        if let ProcessKey::Run(run) = key {
            records.by_key.remove(&ProcessKey::Unopenable(run.pid));
        }
        let new = records.by_key.insert(key);
        let run = key.run().filter(|_| new);
        if let Some(runs) = run.and_then(|run| NonEmpty::new(vec![run])) {
            self.watch_runs(runs);
        }
    }

    /// The program a drain's read of a window names, as Core records it,
    /// the record made as the listener's `Process` makes it
    /// (`docs/design/typed-protocol.md`, section 7.2): an unopenable read of
    /// an id whose opened run Core holds names that run, as a failed read
    /// cannot show it to have exited.
    pub(super) fn program_read(&mut self, read: ProcessKey) -> ProcessKey {
        if let ProcessKey::Unopenable(pid) = read {
            let held = self.core.applications.by_key.iter().find(|key| match key {
                ProcessKey::Run(run) => run.pid == pid,
                ProcessKey::Unopenable(_) => false,
            });
            if let Some(held) = held {
                return *held;
            }
        }
        self.started(read);
        read
    }
}
