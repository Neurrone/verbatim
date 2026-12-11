//! The applications Core knows of: one record per program the listener
//! told of, by its key, made and dropped in turn (`docs/porting/state.md`,
//! "Core: `Application`, one per process"; `docs/design/protocol.md`, change
//! 19).

use std::collections::BTreeSet;

use verbatim_protocol::peer::{NonEmpty, ProcessKey, ProcessRun};

use super::cx::Cx;
use super::queue::{Entry, Running};
use crate::core::NotSend;

/// Core's record of each application, by its program's key.
#[derive(Debug, Default)]
pub(crate) struct Applications {
    by_key: BTreeSet<ProcessKey>,
    _not_send: NotSend,
}

impl Applications {
    /// Every opened run it holds a record of, as a listener is to watch
    /// them; `None` with none.
    fn runs(&self) -> Option<NonEmpty<ProcessRun>> {
        NonEmpty::new(self.by_key.iter().filter_map(|key| key.run()).collect())
    }

    #[cfg(test)]
    pub(crate) fn records(&self) -> Vec<String> {
        let records = self.by_key.iter();
        records
            .map(|key| match key {
                ProcessKey::Run(run) => format!("{} created {}", run.pid.0, run.created),
                ProcessKey::Unopenable(pid) => format!("{} unopenable", pid.0),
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
    /// A listener is up: it is to watch every opened run held, any of which
    /// may have exited unseen while no listener ran.
    Listening,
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

    fn run(self, cx: Cx) -> Running {
        Box::pin(async move {
            cx.with(true, move |shared| {
                let records = &mut shared.core.applications;
                let watch = match self.0 {
                    Told::Started(key) => {
                        if let ProcessKey::Run(run) = key {
                            records.by_key.remove(&ProcessKey::Unopenable(run.pid));
                        }
                        let new = records.by_key.insert(key);
                        let run = key.run().filter(|_| new);
                        run.and_then(|run| NonEmpty::new(vec![run]))
                    }
                    Told::Exited(key) => {
                        records.by_key.remove(&key);
                        None
                    }
                    Told::Listening => records.runs(),
                };
                if let Some(runs) = watch {
                    shared.watch_runs(runs);
                }
            });
            Ok(())
        })
    }
}
