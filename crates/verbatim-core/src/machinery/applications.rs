//! The applications Core knows of: one record per program that a reader or
//! Core's shell told of, by its key, made and dropped in turn; and their
//! names, written as they are told.

use std::collections::{BTreeMap, BTreeSet};

use verbatim_model::Pid;
use verbatim_protocol::peer::{AppName, NonEmpty, ProcessKey, ProcessRun, Program};

use super::cx::Cx;
use super::queue::{Entry, Running};
use super::reducer::Shared;
use super::started::About;
use crate::core::NotSend;
use verbatim_control_protocol::JobPlace;

/// Core's record of each application, by its program's key.
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Applications {
    by_key: BTreeSet<ProcessKey>,
    _not_send: NotSend,
}

impl Applications {
    /// Whether the program `key` has its record.
    pub(super) fn holds(&self, key: ProcessKey) -> bool {
        self.by_key.contains(&key)
    }

    /// Records the program `key`, as a test's world begins with it known.
    #[cfg(test)]
    pub(super) fn knows(&mut self, key: ProcessKey) {
        self.by_key.insert(key);
    }

    #[cfg(test)]
    pub(crate) fn records(&self) -> Vec<String> {
        let records = self.by_key.iter();
        records.map(|key| shown(*key)).collect()
    }
}

/// The program `key`, as the tests name it.
#[cfg(test)]
fn shown(key: ProcessKey) -> String {
    match key {
        ProcessKey::Run(run) => format!("{} created {}", run.pid.get(), run.created),
        ProcessKey::Unopenable(pid) => format!("{} unopenable", pid.get()),
    }
}

/// Each program's name, by its key: written as the read that names it arrives,
/// whichever process made it, since the reducer chooses an outpost's rules by it
/// before the queued [`Job`] has recorded the program; dropped as that record is,
/// at its run's exit.
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct ProgramNames {
    #[serde(with = "crate::machinery::saved::pairs")]
    by_key: BTreeMap<ProcessKey, AppName>,
    _not_send: NotSend,
}

/// What a read of a program told Core of its name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Learned {
    /// Its name.
    Named,
    /// Nothing: it is held, or a failed read of an id whose opened run is.
    Nothing,
    /// That it has none that could be read.
    Unnamed,
}

impl ProgramNames {
    /// The name of the program `key`, `None` for one not learned.
    pub(super) fn of(&self, key: ProcessKey) -> Option<&AppName> {
        self.by_key.get(&key)
    }

    /// Keeps the name of `program`, the first that was read of it. An opened run
    /// ends its id's name as unopenable, whose exit is never told.
    pub(super) fn learn(&mut self, program: &Program) -> Learned {
        match program.key {
            ProcessKey::Run(run) => {
                self.by_key.remove(&ProcessKey::Unopenable(run.pid));
            }
            ProcessKey::Unopenable(pid) if self.holds_run(pid) => return Learned::Nothing,
            ProcessKey::Unopenable(_) => {}
        }
        match (self.by_key.get(&program.key), &program.name) {
            (Some(AppName::Read(_)), _) | (Some(AppName::NotRead), AppName::NotRead) => {
                return Learned::Nothing;
            }
            (Some(AppName::NotRead) | None, _) => {}
        }
        self.by_key.insert(program.key, program.name.clone());
        match program.name {
            AppName::Read(_) => Learned::Named,
            AppName::NotRead => Learned::Unnamed,
        }
    }

    /// Each program by its key, with its name.
    #[cfg(test)]
    pub(crate) fn names(&self) -> Vec<String> {
        let names = self.by_key.iter();
        names
            .map(|(key, name)| {
                let name = name.read().map_or("unnamed", |name| name.as_str());
                format!("{} {name}", shown(*key))
            })
            .collect()
    }

    /// Whether an opened run of the process `pid` is held.
    fn holds_run(&self, pid: Pid) -> bool {
        let run = |created| ProcessKey::Run(ProcessRun { pid, created });
        self.by_key.range(run(0)..=run(u64::MAX)).next().is_some()
    }

    /// The program `key` exited.
    fn forget(&mut self, key: ProcessKey) {
        self.by_key.remove(&key);
    }
}

/// What the listener told of a program, run in turn so that the record is
/// made and dropped in order with the jobs that read it.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct Job(pub(super) Told);

/// The same, as the reducer writes it.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub(super) enum Told {
    /// The program runs: its record is made unless it is held, and an
    /// opened run is watched. A record of its id as unopenable ends, as its
    /// exit is never told and an id names one process at once.
    Started(ProcessKey),
    /// It exited: its record is dropped, and its name.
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

    fn about(&self) -> About {
        let (Told::Started(key) | Told::Exited(key)) = self.0;
        About::place(JobPlace::Program(key))
    }

    fn run(self, cx: Cx) -> Running {
        Box::pin(async move {
            cx.with(true, move |shared| match self.0 {
                Told::Started(key) => shared.started(key),
                Told::Exited(key) => {
                    shared.core.applications.by_key.remove(&key);
                    shared.core.names.forget(key);
                }
            });
            Ok(())
        })
    }
}

impl Shared {
    /// The program `key` runs: its record is made unless it is held, and an
    /// opened run is watched. A record of its id as unopenable ends, as its
    /// exit is never told and an id names one process at once.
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
    /// the record made as the listener's `Process` makes it:
    /// an unopenable read of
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
