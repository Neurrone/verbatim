//! Core's wait on its port, its own value, which holds no recorder: it
//! writes no line, and what it brought is written as its turn takes it.

use verbatim_core_rewrite::Wake;
use verbatim_live::core_shell::door::link::{Completion, RootPort, SleepTimer, Slept, Woke};
use verbatim_live::core_shell::door::run::left_until;
use verbatim_protocol::peer::Time;

use super::ToCore;

/// Core's port and the timer its sleeps end by.
pub(super) struct Waiting {
    port: RootPort<ToCore>,
    /// The high-resolution timer a job's sleep is timed on, used for that wait
    /// only.
    sleep: SleepTimer,
}

/// What ended a wait.
#[derive(Debug)]
pub(super) enum Came {
    /// The next item, in the order they reached the port.
    Item(ToCore),
    /// A completion on the port: a child's write, or the guardian's pipe's.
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
        Ok(Self { port, sleep })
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
            let left = |at: Time| left_until(at.0);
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
                Woke::Item(item) => return Ok(Came::Item(item)),
                Woke::Io(completion) => return Ok(Came::Io(completion)),
                Woke::Due => {
                    if let Some(due) = due {
                        return Ok(Came::Due(due.at()));
                    }
                }
            }
        }
    }

    /// The port, for a wait of Core's exit and a child's pipe.
    pub(super) const fn port(&mut self) -> &mut RootPort<ToCore> {
        &mut self.port
    }
}

#[cfg(test)]
mod tests;
