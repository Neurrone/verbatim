//! The applications Core knows of: one record per program the listener
//! told of, by its key, made and dropped in turn, holding each window's API
//! verdict (`docs/porting/state.md`, "Core: `Application`, one per process";
//! `docs/design/protocol.md`, change 19).

use std::collections::BTreeMap;

use verbatim_model::peer::batch::Verdict as Standing;
use verbatim_model::peer::{NonEmpty, ProcessKey, ProcessRun, Time};
use verbatim_model::request::{Probe, probe_stands};
use verbatim_model::{Backend, WindowHandle};

use super::cx::Cx;
use super::queue::{Entry, Running};
use crate::core::NotSend;

/// Core's record of each application, by its program's key.
#[derive(Debug, Default)]
pub(crate) struct Applications {
    by_key: BTreeMap<ProcessKey, Application>,
    _not_send: NotSend,
}

/// One application.
#[derive(Debug, Default)]
struct Application {
    /// The API verdict of each window probed, NVDA's `UIAWindowHandleCache`
    /// (`UIAHandler/__init__.py` 1368 to 1381); a window not probed has none.
    backends: BTreeMap<WindowHandle, Verdict>,
}

/// A window's API verdict, from a probe begun at `at`: it stands for half a
/// second from then ([`probe_stands`]); each answer's API is
/// [`ProviderAnswer::backend`](verbatim_model::request::ProviderAnswer::backend)'s.
#[derive(Clone, Copy, Debug)]
struct Verdict {
    by: Backend,
    at: Time,
}

impl Applications {
    /// The verdict on `window` of `program` that stands at `now`.
    pub(crate) fn standing(
        &self,
        program: ProcessKey,
        window: WindowHandle,
        now: Time,
    ) -> Option<Backend> {
        let verdict = self.by_key.get(&program)?.backends.get(&window)?;
        probe_stands(verdict.at.0, now.0).then_some(verdict.by)
    }

    /// Every verdict of `program` that stands at `now`, as a walk is sent
    /// them.
    pub(crate) fn all_standing(&self, program: ProcessKey, now: Time) -> Vec<Standing> {
        let Some(application) = self.by_key.get(&program) else {
            return Vec::new();
        };
        let backends = application.backends.iter();
        let standing = backends.filter(|(_, verdict)| probe_stands(verdict.at.0, now.0));
        let standing = standing.map(|(window, verdict)| Standing {
            window: *window,
            backend: verdict.by,
        });
        standing.collect()
    }

    /// Writes each of `probes` as its window's verdict, standing from the
    /// probe's start, unless a verdict on it stands at `now`, as NVDA's
    /// cache keeps the first answer of its half second. A program with no
    /// record, one never told of or since ended, keeps none.
    pub(crate) fn write_probes(&mut self, program: ProcessKey, probes: &[Probe], now: Time) {
        for probe in probes {
            if self.standing(program, probe.window, now).is_some() {
                continue;
            }
            let Some(application) = self.by_key.get_mut(&program) else {
                return;
            };
            let by = probe.answer.backend();
            let at = Time(probe.began_us);
            application
                .backends
                .insert(probe.window, Verdict { by, at });
        }
    }

    /// Every opened run it holds a record of, as a listener is to watch
    /// them; `None` with none.
    fn runs(&self) -> Option<NonEmpty<ProcessRun>> {
        NonEmpty::new(self.by_key.keys().filter_map(|key| key.run()).collect())
    }

    #[cfg(test)]
    pub(crate) fn records(&self) -> Vec<String> {
        let records = self.by_key.keys();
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
                        let new = !records.by_key.contains_key(&key);
                        records.by_key.entry(key).or_default();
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
