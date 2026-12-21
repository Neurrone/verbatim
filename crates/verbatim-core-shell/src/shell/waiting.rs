//! Core's wait on its port, its own value, which holds no recorder: it
//! writes no line, and what it brought is written as its turn takes it.

use std::collections::VecDeque;
use std::time::Duration;

use verbatim_core_rewrite::Wake;
use verbatim_live::core_shell::door::link::{Completion, RootPort, SleepTimer, Slept, Woke};
use verbatim_live::core_shell::door::run::now_us;
use verbatim_protocol::peer::Time;

use super::ToCore;

/// Core's port, what its inbox gave and the timer its sleeps end by.
pub(super) struct Waiting {
    port: RootPort<ToCore>,
    /// What the inbox gave and no turn has taken, in the order it came.
    held: VecDeque<ToCore>,
    /// The high-resolution timer a job's sleep is timed on, used for that wait
    /// only.
    sleep: SleepTimer,
}

/// What ended a wait.
#[derive(Debug)]
pub(super) enum Came {
    /// An item of the inbox, given one at a time.
    Item(ToCore),
    /// A completion on the port: a child's write or the hook's ring.
    Io(Completion),
    /// The port's timeout for the wake asked for, due at this time.
    Due(Time),
    /// The sleep's own timer, its end due at this time.
    Slept(Time),
}

impl Waiting {
    /// Waits on `port`.
    ///
    /// # Errors
    ///
    /// Its sleep timer could not be made.
    pub(super) fn new(mut port: RootPort<ToCore>) -> std::io::Result<Self> {
        let sleep = port.sleep_timer()?;
        Ok(Self {
            port,
            held: VecDeque::new(),
            sleep,
        })
    }

    /// Waits till something comes or `due` does, calling `idle` just before
    /// it blocks. A sleep's end is timed on its own high-resolution timer;
    /// every other wake keeps the port's whole milliseconds. The timer may
    /// go off early: whoever takes the wake reads the clock for it.
    ///
    /// # Errors
    ///
    /// The wait failed.
    pub(super) fn wait(
        &mut self,
        due: Option<Wake>,
        mut idle: impl FnMut(),
    ) -> std::io::Result<Came> {
        loop {
            if let Some(next) = self.next_waiting() {
                return Ok(Came::Item(next));
            }
            let left = |at: Time| Duration::from_micros(at.0.saturating_sub(now_us()));
            idle();
            let woke = match due {
                Some(Wake::Sleep(at)) => match self.port.wait_for_sleep(&self.sleep, left(at))? {
                    Slept::Ended => return Ok(Came::Slept(at)),
                    Slept::Woke(woke) => woke,
                },
                Some(Wake::Timer(at)) => self.port.wait(Some(left(at)))?,
                None => self.port.wait(None)?,
            };
            match woke {
                Woke::Inbox(items) => self.held.extend(items),
                Woke::Io(completion) => return Ok(Came::Io(completion)),
                Woke::Due => {
                    if let Some(due) = due {
                        return Ok(Came::Due(due.at()));
                    }
                }
            }
        }
    }

    /// The next of what an earlier wake brought, with no wait.
    pub(super) fn next_waiting(&mut self) -> Option<ToCore> {
        self.held.pop_front()
    }

    /// The port, for a wait of Core's exit and a child's pipe.
    pub(super) const fn port(&mut self) -> &mut RootPort<ToCore> {
        &mut self.port
    }

    /// What the inbox gave and no turn took.
    pub(super) fn take_waiting(&mut self) -> VecDeque<ToCore> {
        std::mem::take(&mut self.held)
    }
}

#[cfg(test)]
mod tests;
