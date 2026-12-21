//! The workers a reader's shell holds, and the rules of what the root does
//! with one, live and replayed: a job, an end or an abandonment of a worker
//! the shell does not hold is a defect that ends the reader. Only this
//! module looks a worker up for what the root does, or lets one go, so no
//! shell has a rule of its own (Claude, 2026-12-22). A shell reaches them
//! for its own work alone: a checkpoint's items, cancels and the clean end.

use std::collections::BTreeMap;
use std::fmt::Debug;

use verbatim_windows_calls::api::Sends;

use super::{Defect, Link};
use crate::crew::WorkerId;
use crate::job::ToWorker;
use crate::role::Hears;

/// A worker as the main thread reaches it.
pub trait Works<E: Debug, S: Hears<E>> {
    /// A message its thread, having ended, cannot take.
    type Unsent;

    /// Sends it `message`, its `send` line written by `by`.
    ///
    /// # Errors
    ///
    /// Its thread has ended, which only a defect does: the message comes
    /// back.
    fn post(&mut self, message: ToWorker<E, S>, by: &impl Sends) -> Result<(), Self::Unsent>;

    /// Abandons it to the call it is in.
    fn abandon(&mut self);
}

/// The workers started and not yet sent their end, abandoned ones among
/// them.
#[derive(Debug)]
pub struct Workers<W>(BTreeMap<WorkerId, W>);

impl<W> Default for Workers<W> {
    fn default() -> Self {
        Self(BTreeMap::new())
    }
}

impl<W> Workers<W> {
    /// Each worker, by its id.
    pub fn iter(&self) -> impl Iterator<Item = (WorkerId, &W)> {
        self.0.iter().map(|(id, worker)| (*id, worker))
    }

    /// Each worker.
    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut W> {
        self.0.values_mut()
    }

    /// Each worker, given up at the reader's clean end.
    pub fn into_values(self) -> impl Iterator<Item = W> {
        self.0.into_values()
    }

    /// Whether it holds `id`.
    #[cfg(feature = "replay")]
    pub(crate) fn holds(&self, id: WorkerId) -> bool {
        self.0.contains_key(&id)
    }

    /// Holds `worker`, which is worker `id`, started.
    pub(crate) fn hold(&mut self, id: WorkerId, worker: W) {
        self.0.insert(id, worker);
    }
}

/// Gives worker `id` a job.
pub(super) fn job<E: Debug, S: Hears<E>, L: Link<E, S>>(
    link: &mut L,
    id: WorkerId,
    job: ToWorker<E, S>,
    by: &impl Sends,
) -> Result<(), Defect> {
    let Some(worker) = link.workers().0.get_mut(&id) else {
        return Err(Defect("a job for a worker the shell has no channel for"));
    };
    worker.post(job, by).map_err(|unsent| {
        link.keep(unsent);
        Defect("a job for a worker whose thread has ended")
    })
}

/// Sends worker `id` its end, after which the shell holds it no more.
pub(super) fn end<E: Debug, S: Hears<E>, L: Link<E, S>>(
    link: &mut L,
    id: WorkerId,
    end: ToWorker<E, S>,
    by: &impl Sends,
) -> Result<(), Defect> {
    let Some(mut worker) = link.workers().0.remove(&id) else {
        return Err(Defect("the end of a worker the shell has no channel for"));
    };
    // A worker's thread ends only at its end: after a panic it waits for
    // that end.
    if let Err(unsent) = worker.post(end, by) {
        link.keep(unsent);
        return Err(Defect("the end of a worker whose thread has ended"));
    }
    link.ended(id, worker);
    Ok(())
}

/// Abandons worker `id` to the call it is in.
pub(super) fn abandon<E: Debug, S: Hears<E>, L: Link<E, S>>(
    link: &mut L,
    id: WorkerId,
) -> Result<(), Defect> {
    let Some(worker) = link.workers().0.get_mut(&id) else {
        return Err(Defect(
            "the abandonment of a worker the shell has no channel for",
        ));
    };
    worker.abandon();
    Ok(())
}
