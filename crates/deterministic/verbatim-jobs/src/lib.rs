//! Jobs that wait, run one at a time: what waits, the one at the front and
//! those paused under it, the rounds, the pump between two rounds, and the
//! timers.
//!
//! It decides what runs next and calls nobody: its user owns the loop, asks
//! [`Jobs::next`] what is next, runs it to its next wait or its end, and says
//! which it was ([`Jobs::stopped`], [`Jobs::ended`]), by the [`Out`] that came
//! with it. What is asked out of turn changes nothing and is refused. It holds its user's
//! things as a container does and looks into none: a question about what waits
//! is asked by its user, over [`Jobs::waiting`].
//!
//! Logic tier, on its user's one thread: it reads no clock, starts nothing, and
//! takes only the type of a time from the protocol.
//!
//! [`Jobs`] holds four: `J`, a job that waits; `A`, one that runs ahead of
//! those; `F`, one started; and `O`, what a started one waits for. [`Queue`]
//! holds two, which are saved with it: `B`, what was heard for the next pump to
//! sort, and `D`, what holds the timer of a delayed pump and cancels it when it
//! is dropped.
//!
//! The queue and the timers are saved and the jobs are not, since a running one
//! cannot be: their user saves only while there is none. It saves the two among
//! records of its own, by their parts ([`Queue::parts`], [`Timers::parts`]).

mod pump;
mod queue;
mod timers;

pub use pump::Urgency;
pub use queue::{EntryId, Idle, Jobs, Next, Out, Queue, Stands};
pub use timers::{TimerNumber, Timers};

#[cfg(test)]
mod tests;
