//! The quiet turn: the reducer's token that Core may be saved, and Core
//! restored from its saved form (`docs/design/trace.md`, "Quiet is a
//! type").

use std::cell::RefCell;
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::mpsc::channel;

use super::{Reducer, Shared};
use crate::core::Core;
use crate::machinery::links::{Owner, Watcher};
use crate::machinery::queue::Jobs;
use crate::machinery::saved::{Restoring, Saved, Unrestorable};

/// The reducer's word that Core is quiet: between steps, after the last
/// step's `write` took the notices, with no job queued, at the front or
/// paused, and no request out that a closure awaits. Only
/// [`Reducer::quiet`] makes one, and it borrows the reducer, so no step
/// runs while it is held; [`Core::save`] takes it. Nothing else makes one:
///
/// ```compile_fail,E0423
/// let quiet = verbatim_core_rewrite::Quiet(std::marker::PhantomData);
/// ```
#[derive(Debug)]
pub struct Quiet<'a>(PhantomData<&'a Reducer>);

/// What keeps Core from being quiet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Busy {
    /// A job is paused under the front ([ADR 0007]'s "a paused job is not
    /// data").
    ///
    /// [ADR 0007]: https://github.com/dicksontan/verbatim/blob/main/books/dev/src/reference/adr/0007-the-rewrite.md
    Paused,
    /// A job is at the front.
    Running,
    /// A job waits in the queue.
    Queued,
    /// A request out is awaited by a closure, which has no saved form.
    Awaited(Awaiter),
}

/// Who awaits a request with a closure.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Awaiter {
    /// The running job.
    Front,
    /// A record, by its ticket.
    Call,
    /// A control request.
    Control,
    /// A test's watch.
    #[cfg(test)]
    TestWatch,
}

/// Why the reducer gave no quiet token: each thing under way, jobs first,
/// then each request out by its owner.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotQuiet(Vec<Busy>);

impl NotQuiet {
    /// What was under way.
    #[must_use]
    pub fn busy(&self) -> &[Busy] {
        &self.0
    }
}

impl Reducer {
    /// Its quiet token, if Core is quiet. A step takes the reducer
    /// mutably, so this is asked only between steps, after the last one's
    /// `write`.
    ///
    /// # Errors
    ///
    /// [`NotQuiet`], with what is under way.
    pub fn quiet(&self) -> Result<Quiet<'_>, NotQuiet> {
        let shared = self.shared.borrow();
        let mut busy = shared.jobs.under_way();
        let requests = shared.core.links.requests();
        busy.extend(requests.into_iter().filter_map(|(_, out)| {
            // A closure owner is classed here to compile, so saving one is
            // never reached.
            let awaiter = match &out.owner {
                Owner::Front(..) => Awaiter::Front,
                Owner::Call(_) => Awaiter::Call,
                Owner::Control(_) => Awaiter::Control,
                #[cfg(test)]
                Owner::Watch(Watcher::Test(_)) => Awaiter::TestWatch,
                Owner::Watch(Watcher::Focus(_))
                | Owner::Ping(_)
                | Owner::Registration(_)
                | Owner::Barrier(_) => return None,
            };
            Some(Busy::Awaited(awaiter))
        }));
        if busy.is_empty() {
            Ok(Quiet(PhantomData))
        } else {
            Err(NotQuiet(busy))
        }
    }

    /// Core restored from `saved`, at a quiet turn, with what `supplied`
    /// supplies; its time is set by its first step.
    ///
    /// # Errors
    ///
    /// [`Unrestorable`] when `saved` is not a saved form of Core's root.
    pub fn restore(saved: &Saved, supplied: Restoring) -> Result<Self, Unrestorable> {
        let (notice, notices) = channel();
        let core = Core::restore(saved, notice, supplied)?;
        let shared = Shared {
            core,
            jobs: Jobs::default(),
            notices,
            effects: Vec::new(),
            #[cfg(feature = "sim")]
            calls: 0,
        };
        Ok(Self {
            shared: Rc::new(RefCell::new(shared)),
        })
    }
}
