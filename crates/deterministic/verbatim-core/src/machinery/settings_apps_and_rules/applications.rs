//! The applications Core knows of: one record per program that a reader or
//! Core's shell told of, by its key, made and dropped in turn.

use std::collections::{BTreeMap, BTreeSet};

use verbatim_model::{Pid, ProgramVersion};
use verbatim_protocol::peer::{ProcessKey, ProcessRun};

use crate::core::NotSend;
use crate::machinery::cx::Cx;
use crate::machinery::jobs::queue::{Entry, Running};
use crate::machinery::reducer::started::About;
use crate::machinery::reducer::{Effect, Shared, ShellAct};
use verbatim_control_protocol::JobPlace;

/// Core's record of each application, by its program's key.
#[derive(Debug, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Applications {
    /// Each run that a reader could open, with what is known of its version.
    #[serde(with = "crate::machinery::saved::pairs")]
    runs: BTreeMap<ProcessRun, Version>,
    /// Each that Windows lets no one open, whose file so has no version either.
    unopenable: BTreeSet<Pid>,
    _not_send: NotSend,
}

/// What Core knows of the version of a run's program.
#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery) enum Version {
    /// No rule needed it, or no read of it has worked.
    #[default]
    NotKnown,
    /// It is this, none for a program that gives none. The program keeps it while it
    /// runs, as an app module does (`nvda/source/appModuleHandler.py` 558 to 600).
    Is(Option<ProgramVersion>),
}

impl Applications {
    /// Whether the program `key` has its record.
    pub(in crate::machinery) fn holds(&self, key: ProcessKey) -> bool {
        match key {
            ProcessKey::Run(run) => self.runs.contains_key(&run),
            ProcessKey::Unopenable(pid) => self.unopenable.contains(&pid),
        }
    }

    /// Makes the record of the program `key` unless it is held, and says whether it is
    /// new.
    fn add(&mut self, key: ProcessKey) -> bool {
        let new = !self.holds(key);
        match key {
            ProcessKey::Run(run) => {
                self.runs.entry(run).or_default();
            }
            ProcessKey::Unopenable(pid) => {
                self.unopenable.insert(pid);
            }
        }
        new
    }

    /// What is known of the version of the program of `run`.
    pub(in crate::machinery) fn version(&self, run: ProcessRun) -> Version {
        self.runs.get(&run).cloned().unwrap_or_default()
    }

    /// Keeps the version read of the program of `run`, which is dropped with its
    /// record: one that has exited has none to keep it in.
    pub(in crate::machinery) fn version_read(
        &mut self,
        run: ProcessRun,
        version: Option<ProgramVersion>,
    ) {
        if let Some(known) = self.runs.get_mut(&run) {
            *known = Version::Is(version);
        }
    }

    /// Records the program `key`, as a test's world begins with it known.
    #[cfg(test)]
    pub(in crate::machinery) fn knows(&mut self, key: ProcessKey) {
        self.add(key);
    }

    #[cfg(test)]
    pub(crate) fn records(&self) -> Vec<String> {
        let runs = self.runs.keys().copied().map(ProcessKey::Run);
        let unopenable = self.unopenable.iter().copied();
        let unopenable = unopenable.map(ProcessKey::Unopenable);
        runs.chain(unopenable).map(shown).collect()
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

/// What the listener told of a program, run in turn so that the record is
/// made and dropped in order with the jobs that read it.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub struct Job(pub(in crate::machinery) Told);

/// The same, as the reducer writes it.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery) enum Told {
    /// The program runs: its record is made unless it is held, and an
    /// opened run is watched. A record of its id as unopenable ends, as its
    /// exit is never told and an id names one process at once.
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

    fn about(&self) -> About {
        let (Told::Started(key) | Told::Exited(key)) = self.0;
        About::place(JobPlace::Program(key))
    }

    fn run(self, cx: Cx) -> Running {
        Box::pin(async move {
            cx.with(true, move |shared| match self.0 {
                Told::Started(key) => shared.started(key),
                Told::Exited(key) => {
                    let records = &mut shared.core.applications;
                    match key {
                        ProcessKey::Run(run) => _ = records.runs.remove(&run),
                        ProcessKey::Unopenable(pid) => _ = records.unopenable.remove(&pid),
                    }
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
            records.unopenable.remove(&run.pid);
        }
        let new = records.add(key);
        let run = key.run().filter(|_| new);
        if let Some(run) = run {
            self.effects.push(Effect::Act(ShellAct::Watch(run)));
        }
    }

    /// The program a drain's read of a window names, as Core records it,
    /// the record made as the listener's `Process` makes it:
    /// an unopenable read of
    /// an id whose opened run Core holds names that run, as a failed read
    /// cannot show it to have exited.
    pub(in crate::machinery) fn program_read(&mut self, read: ProcessKey) -> ProcessKey {
        if let ProcessKey::Unopenable(pid) = read {
            let mut runs = self.core.applications.runs.keys();
            if let Some(held) = runs.find(|run| run.pid == pid) {
                return ProcessKey::Run(*held);
            }
        }
        self.started(read);
        read
    }
}
