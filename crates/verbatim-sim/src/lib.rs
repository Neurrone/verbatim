//! The simulator (`docs/design/rewrite/design.md`, "The simulator"): Core's
//! real step against fake peers, with the clock, the pipes, every peer's
//! start and end and every fault chosen from a seed, and each run checked by
//! the design's invariants.

// Unit tests may panic, index, cast and compute freely
// (`docs/design/lints-and-unsafe.md`, section 1).
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::exit,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::panic_in_result_fn,
        clippy::string_slice,
        clippy::unreachable,
        clippy::unwrap_in_result,
        clippy::unwrap_used
    )
)]

mod check;
mod choices;
mod fake;
mod jobs;
mod run;
mod shell;
#[cfg(test)]
mod tests;
mod world;

use verbatim_core_rewrite::{Driver, Dump, Effect, Input};
use verbatim_model::peer::Time;

pub use check::{Broken, MOST_KEPT, Report, Reports, Rule, Wrong};
pub use choices::Choices;
pub use run::{Fault, PressJob, Profile, Ran, replayed, seeded, shrunk};

/// A process's logic, as the simulator runs it.
pub trait Process {
    /// What it takes.
    type Input;
    /// What it does.
    type Effect;
    /// What it shows of itself.
    type Dump;

    /// Takes `input` at `now`.
    fn step(&mut self, input: Self::Input, now: Time) -> Vec<Self::Effect>;

    /// When it is next to be woken.
    fn next_due(&self) -> Option<Time>;

    /// Its records' state.
    fn dump(&self) -> Self::Dump;
}

impl Process for Driver {
    type Input = Input;
    type Effect = Effect;
    type Dump = Dump;

    fn step(&mut self, input: Input, now: Time) -> Vec<Effect> {
        Self::step(self, input, now)
    }

    fn next_due(&self) -> Option<Time> {
        Self::next_due(self)
    }

    fn dump(&self) -> Dump {
        Self::dump(self)
    }
}
