//! The quiet turn: the reducer's token that Core may be saved, and Core
//! restored from its saved form (`books/dev/src/explanation/design/dumps.md`,
//! "The quiet turn").

use std::any::Any;
use std::cell::RefCell;
use std::marker::PhantomData;
use std::rc::Rc;
use std::sync::mpsc::channel;

use super::{Reducer, Shared};
use crate::core::Core;
use crate::machinery::links::{LaunchTicket, Owner, Watcher};
use crate::machinery::queue::Jobs;
use crate::machinery::saved::{Restoring, Saved, Unrestorable};

/// The reducer's word that Core is quiet: between steps, after the last
/// step's `write` took the notices, with no job queued, at the front or
/// paused, no request out that a closure awaits, and no reload under way. Only
/// [`Reducer::quiet`] makes one, and it borrows the reducer, so no step
/// runs while it is held; [`Core::save`] takes it. Nothing else makes one.
#[derive(Debug)]
pub struct Quiet<'a>(PhantomData<&'a Reducer>);

/// What keeps Core from being quiet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Busy {
    /// A job is paused under the front (ADR 0007, "a paused job is not
    /// data").
    Paused,
    /// A job is at the front.
    Running,
    /// A job waits in the queue.
    Queued,
    /// A request out is awaited by the running job's closure, which has no
    /// saved form.
    AwaitedByFront,
    /// A request out is awaited by a record's closure, by its ticket.
    AwaitedByCall,
    /// A request out is awaited by a control request's closure.
    AwaitedByControl,
    /// A reload of the rules is under way, whose reply has no saved form.
    Reloading,
    /// A watch out is a test's, by a closure.
    #[cfg(test)]
    AwaitedByTestWatch,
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
                Owner::Front(..) => Busy::AwaitedByFront,
                Owner::Call(_) => Busy::AwaitedByCall,
                Owner::Control(_) => Busy::AwaitedByControl,
                #[cfg(test)]
                Owner::Watch(Watcher::Test(_)) => Busy::AwaitedByTestWatch,
                Owner::Watch(Watcher::Focus(_))
                | Owner::Ping(_)
                | Owner::Registration(_)
                | Owner::Barrier(_) => return None,
            };
            Some(awaiter)
        }));
        if shared.core.reducer.reload.is_under_way() {
            busy.push(Busy::Reloading);
        }
        if busy.is_empty() {
            Ok(Quiet(PhantomData))
        } else {
            Err(NotQuiet(busy))
        }
    }

    /// Core restored from `saved`, at a quiet turn, with what `supplied`
    /// supplies; its time is set by its first step. With it come the
    /// tickets of the launches its records hold pending, which only a
    /// restore makes again, since a live Core is never restored. A kind of
    /// ticket that may be out at a quiet turn is given here; any other
    /// keeps Core from being quiet, by a [`Busy`] of its own.
    ///
    /// # Errors
    ///
    /// [`Unrestorable`] when `saved` is not a saved form of Core's root.
    ///
    /// A restore that fails part-way drops what it had restored, and that
    /// acts as a live drop does: a restored pipe goes to `supplied`'s
    /// stray, a restored idle waiter answers abandoned into its answer
    /// sink, and a restored token sends its notice to a reducer no one
    /// runs. The corrupt part is reported first, as the error; what is
    /// reported after it is noise of the parts dropped.
    pub fn restore(saved: &Saved, supplied: Restoring) -> Result<Restored, Unrestorable> {
        let (notice, notices) = channel();
        let core = Core::restore(saved, notice, supplied)?;
        let mut tickets = Vec::<Box<dyn Any>>::new();
        for launch in core.links.launches_pending() {
            tickets.push(Box::new(LaunchTicket::new(launch)));
        }
        let shared = Shared {
            core,
            jobs: Jobs::default(),
            notices,
            effects: Vec::new(),
            end: None,
            #[cfg(feature = "sim")]
            calls: 0,
        };
        Ok(Restored {
            reducer: Self {
                shared: Rc::new(RefCell::new(shared)),
            },
            tickets,
        })
    }
}

/// Core restored ([`Reducer::restore`]): its reducer, and the tickets it
/// still awaits, each answered once as a live act's is, in the form
/// [`ShellAct::ticket`](super::ShellAct::ticket) gives.
#[derive(Debug)]
pub struct Restored {
    reducer: Reducer,
    tickets: Vec<Box<dyn Any>>,
}

impl Restored {
    /// The reducer, and the tickets it awaits.
    #[must_use]
    pub fn into_parts(self) -> (Reducer, Vec<Box<dyn Any>>) {
        (self.reducer, self.tickets)
    }
}
