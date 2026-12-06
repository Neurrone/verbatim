//! The applications Core knows of: one record per process the listener
//! told of, made and dropped in turn, holding each window's API verdict
//! (`docs/porting/state.md`, "Core: `Application`, one per process").

use std::collections::BTreeMap;

use verbatim_model::peer::batch::Verdict as Standing;
use verbatim_model::peer::{ProcessKey, Time};
use verbatim_model::request::{Probe, probe_stands};
use verbatim_model::{Backend, Pid, WindowHandle};

use super::cx::Cx;
use super::queue::{Entry, Running};
use crate::core::NotSend;

/// Core's record of each application, by its process.
#[derive(Debug, Default)]
pub(crate) struct Applications {
    by_process: BTreeMap<Pid, Application>,
    _not_send: NotSend,
}

/// One application.
#[derive(Debug)]
struct Application {
    /// Which run of its process it is.
    process: ProcessKey,
    /// The API verdict of each window probed, NVDA's `UIAWindowHandleCache`
    /// (`UIAHandler/__init__.py` 1368 to 1381); a window not probed has none.
    backends: BTreeMap<WindowHandle, Verdict>,
}

/// A window's API verdict, from a probe begun at `at`: it stands for half a
/// second from then ([`probe_stands`]).
// TODO(port): a probe that failed apart from one that found no provider,
// once a reader tells them apart; each is MSAA, as NVDA's helper returns
// false on an error (`UIAHandler/__init__.py` 1206 to 1365).
#[derive(Clone, Copy, Debug)]
struct Verdict {
    by: Backend,
    at: Time,
}

impl Applications {
    /// The verdict on `window` of `process` that stands at `now`.
    pub(crate) fn standing(
        &self,
        process: Pid,
        window: WindowHandle,
        now: Time,
    ) -> Option<Backend> {
        let verdict = self.by_process.get(&process)?.backends.get(&window)?;
        probe_stands(verdict.at.0, now.0).then_some(verdict.by)
    }

    /// Every verdict of `process` that stands at `now`, as a walk is sent
    /// them.
    pub(crate) fn all_standing(&self, process: Pid, now: Time) -> Vec<Standing> {
        let Some(application) = self.by_process.get(&process) else {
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
    /// cache keeps the first answer of its half second. An application not
    /// told of keeps none.
    pub(crate) fn write_probes(&mut self, process: Pid, probes: &[Probe], now: Time) {
        for probe in probes {
            if self.standing(process, probe.window, now).is_some() {
                continue;
            }
            let Some(application) = self.by_process.get_mut(&process) else {
                return;
            };
            let by = if probe.provider {
                Backend::Uia
            } else {
                Backend::Msaa
            };
            let at = Time(probe.began_us);
            application
                .backends
                .insert(probe.window, Verdict { by, at });
        }
    }
}

/// What the listener told of a process, run in turn so that the record is
/// made and dropped in order with the jobs that read it.
#[derive(Clone, Copy, Debug)]
pub struct Job(pub(super) Told);

/// The same, as the driver writes it.
#[derive(Clone, Copy, Debug)]
pub(super) enum Told {
    /// The process runs: its record is made, or made again for a new run.
    Started(Pid, ProcessKey),
    /// It exited: its record is dropped.
    Exited(Pid),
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

    fn run(self, mut cx: Cx) -> Running {
        Box::pin(async move {
            cx.change(move |core| {
                let records = &mut core.applications.by_process;
                match self.0 {
                    Told::Started(pid, process) => {
                        let same = records.get(&pid).is_some_and(|it| it.process == process);
                        if !same {
                            let backends = BTreeMap::new();
                            records.insert(pid, Application { process, backends });
                        }
                    }
                    Told::Exited(pid) => {
                        records.remove(&pid);
                    }
                }
            });
            Ok(())
        })
    }
}
