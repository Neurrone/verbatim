//! When Core is ready, and what its start waits for.

use super::{Effect, POOL, Shared};
use crate::machinery::focus;
use crate::machinery::processes::links::Peer;

/// Whether Core has said it is ready.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum Readiness {
    /// Not yet: whether its keyboard hook is installed, and whether a
    /// listener has answered the `Barrier` that follows its desktop
    /// registration. Its other facts are read from Core's records as it is
    /// checked.
    Waiting { hooked: bool, registered: bool },
    /// Every fact but the committed focus has held, so the startup focus job
    /// was queued, once. Its other facts are read from Core's records as it
    /// is checked.
    Focusing,
    /// It has.
    Said,
}

impl Shared {
    /// Says Core is ready, once, when every fact of its readiness holds;
    /// checked at the end of every step, since children come up out of turn.
    pub(in crate::machinery) fn say_ready(&mut self) {
        if self.core.reducer.readiness == Readiness::Focusing
            && self.core.reducer.speech_settings.runs()
            && self.up()
            && self.core.focus.focused().is_some()
        {
            self.core.reducer.readiness = Readiness::Said;
            self.effects.push(Effect::Ready);
        }
    }

    /// Whether Core's own outpost and two of the pool are up.
    fn up(&self) -> bool {
        let links = &self.core.links;
        links.is_up(Peer::Outpost(self.core.own)) && links.pool().1 >= POOL
    }

    /// Whether the first listener has yet to answer its registration, before which no
    /// focus is taken from an event: the listener lets go of the UI Automation ones, so
    /// a window told of then would stand for the focus in it, which no one told. The
    /// start's own read, which waits for the answer, finds what has the focus by then.
    /// NVDA sets its hooks only once its handlers are added, and waits two seconds at
    /// most for that (`core.py` 896 and 904, `UIAHandler/__init__.py` 568 to 574); here
    /// a registration not made by its deadline ends the listener, and the next one's
    /// events are taken at once.
    pub(in crate::machinery) fn awaits_first_registration(&self) -> bool {
        let waits = matches!(
            self.core.reducer.readiness,
            Readiness::Waiting {
                registered: false,
                ..
            }
        );
        waits && !self.core.peers.has_failed(Peer::Listener)
    }

    /// Queues the startup focus job once every fact of readiness but the
    /// committed focus holds, as NVDA queues `_setInitialFocus` once its
    /// handlers are up, behind any focus already queued (`core.py` 983).
    /// Checked as each step's input is taken, since those facts change only
    /// by inputs, so the job runs in that step.
    pub(in crate::machinery) fn queue_initial_focus(&mut self) {
        let waiting = Readiness::Waiting {
            hooked: true,
            registered: true,
        };
        if self.core.reducer.readiness == waiting && self.up() {
            self.core.reducer.readiness = Readiness::Focusing;
            self.queue(focus::Job::initial().into());
        }
    }
}
