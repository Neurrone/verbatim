//! Core's shell in the rewrite (`docs/design/protocol.md`, change 1): the
//! loop of Core's thread, which steps Core's reducer and applies its effects
//! in order, the resource table of the children it launches, the launch
//! threads, and the shell I/O thread that reads every child's pipe
//! (`books/dev/src/reference/crates/verbatim-core-shell.md`). Its code is
//! safe: every unsafe call is in the wrapper crates it calls, but for the
//! executable's start.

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
#![forbid(unsafe_code)]

pub mod control;
pub mod harness;
pub mod keys;
pub mod launch;
pub mod log;
pub mod shell;
pub mod speech;
pub mod table;
pub mod windows;

use std::collections::VecDeque;
use std::convert::Infallible;

use verbatim_core_rewrite::commands;
use verbatim_core_rewrite::{Effect, Input, Reducer};
use verbatim_input::HookedKey;
use verbatim_model::peer::Time;

/// What steps Core: its reducer.
pub trait Steps {
    /// Takes `input` at `now`, and says what to do, in order.
    fn step(&mut self, input: Input, now: Time) -> Vec<Effect>;

    /// When it is next to step `Input::Time`: the one record of its wake,
    /// read after each step, never copied.
    fn next_due(&self) -> Option<Time>;

    /// What a key the keyboard hook decided comes to in inputs, its gesture
    /// resolved against the records as they are now, when the key is taken
    /// to be stepped next (ADR 0003, "Keys and commands").
    fn key(&self, hooked: &HookedKey) -> Vec<Input>;

    /// Answers a read of the control plane's from its records as they are
    /// now, between two steps.
    fn read(&self, read: control::Read);
}

impl Steps for Reducer {
    fn step(&mut self, input: Input, now: Time) -> Vec<Effect> {
        Self::step(self, input, now)
    }

    fn next_due(&self) -> Option<Time> {
        Self::next_due(self)
    }

    fn key(&self, hooked: &HookedKey) -> Vec<Input> {
        verbatim_core_rewrite::hooked(&self.core(), hooked, commands::resolve)
    }

    fn read(&self, read: control::Read) {
        read.answer(|| self.status(), || self.focus_report());
    }
}

/// What Core's loop waits on and applies effects through: Core's shell.
pub trait Shell {
    /// One thing a wait brought, taken in turn.
    type Woken;

    /// The run's time now.
    fn now(&self) -> Time;

    /// Applies one effect. An effect whose result is known at once puts its
    /// input on `inline`, to be stepped after the rest of its list.
    fn apply(&mut self, effect: Effect, inline: &mut Vec<Input>);

    /// Waits until something comes, or `due`, the reducer's next wake, has
    /// come.
    ///
    /// # Errors
    ///
    /// The error of a wait that failed, which ends Core.
    fn wait(&mut self, due: Option<Time>) -> std::io::Result<Vec<Self::Woken>>;

    /// What a thing a wait brought comes to for the reducer, taken just
    /// before it is stepped, so that the shell's records move with the
    /// reducer's, and a key is resolved against `reducer`'s records as
    /// they are then ([`Steps::key`]).
    fn take<D: Steps>(&mut self, woken: Self::Woken, reducer: &D) -> Vec<Input>;
}

/// Runs Core's loop on this thread: first `Input::Time` at the start, which
/// brings out the effects `Reducer::new` queued, the listener's launch
/// among them; then, for each thing a wait brings, `Input::Time` first when
/// the reducer's next wake is due, then what it brought. Returns only when a
/// wait fails.
///
/// # Errors
///
/// The error of the wait that failed.
pub fn serve<D: Steps, S: Shell>(reducer: &mut D, shell: &mut S) -> std::io::Result<Infallible> {
    steps(reducer, shell, vec![Input::Time]);
    loop {
        for woken in shell.wait(reducer.next_due())? {
            if reducer.next_due().is_some_and(|due| due <= shell.now()) {
                steps(reducer, shell, vec![Input::Time]);
            }
            let inputs = shell.take(woken, reducer);
            steps(reducer, shell, inputs);
        }
    }
}

/// Serves `reducer` until a wait fails, then hands the wait's error to
/// `end` with the reducer still held: Core's end ends the process there, so
/// no live child's open pipe is dropped and taken for a stray
/// (`verbatim_core_rewrite::Open`).
pub fn serve_to_end<D: Steps, S: Shell, R>(
    mut reducer: D,
    shell: &mut S,
    end: impl FnOnce(&std::io::Error, D) -> R,
) -> R {
    let Err(error) = serve(&mut reducer, shell);
    end(&error, reducer)
}

/// Steps `inputs` in order, applying each step's effects in order. The
/// inputs an effect gives at once are stepped only after the whole list
/// that made them, in the order made, each one's own effects applied the
/// same way, so that no job's effects come between two of an earlier
/// step's (`docs/design/protocol.md`, change 1, "the shell's next input").
pub fn steps<D: Steps, S: Shell>(reducer: &mut D, shell: &mut S, inputs: Vec<Input>) {
    let mut queue = VecDeque::from(inputs);
    while let Some(input) = queue.pop_front() {
        let effects = reducer.step(input, shell.now());
        let mut inline = Vec::new();
        for effect in effects {
            shell.apply(effect, &mut inline);
        }
        queue.extend(inline);
    }
}

#[cfg(test)]
mod tests;
