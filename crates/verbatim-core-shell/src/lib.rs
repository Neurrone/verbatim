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
pub mod core_exit;
pub mod first;
pub mod harness;
pub mod keys;
pub mod latency;
pub mod launch;
pub mod locale;
pub mod log;
pub mod shell;
pub mod speech;
pub mod table;
pub mod windows;

use std::any::Any;
use std::collections::VecDeque;
use std::panic::AssertUnwindSafe;

use verbatim_core_rewrite::commands;
use verbatim_core_rewrite::{Effect, Input, Reducer, Wake};
use verbatim_input::HookedKey;
use verbatim_model::peer::Time;

/// What steps Core: its reducer.
pub trait Steps {
    /// Takes `input` at `now`, and says what to do, in order.
    fn step(&mut self, input: Input, now: Time) -> Vec<Effect>;

    /// When it is next to step `Input::Time`, and whether that ends a
    /// job's sleep: the one record of its wake, read after each step, never
    /// copied.
    fn next_due(&self) -> Option<Wake>;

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

    fn next_due(&self) -> Option<Wake> {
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
    /// come: a sleep's on a high-resolution timer.
    ///
    /// # Errors
    ///
    /// The error of a wait that failed, which ends Core.
    fn wait(&mut self, due: Option<Wake>) -> std::io::Result<Vec<Self::Woken>>;

    /// What a thing a wait brought comes to for the reducer, taken just
    /// before it is stepped, so that the shell's records move with the
    /// reducer's, and a key is resolved against `reducer`'s records as
    /// they are then ([`Steps::key`]).
    fn take<D: Steps>(&mut self, woken: Self::Woken, reducer: &D) -> Taken;
}

/// What a thing a wait brought comes to: inputs to step, or a thread of
/// Core's lost, which Core's loop takes between turns as a shell command,
/// never as an input of the reducer's (`docs/design/guardian.md`, section
/// 2.2).
#[derive(Debug)]
pub enum Taken {
    /// Inputs to step, in order.
    Inputs(Vec<Input>),
    /// Another thread of Core's is lost and asks Core to release its held
    /// keys and end.
    Release(Lost),
}

/// A thread, as a panic names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThreadName {
    /// A thread given this name.
    Named(String),
    /// A thread given no name, such as one a dependency started.
    Unnamed(std::thread::ThreadId),
}

impl ThreadName {
    /// Whether this is the thread named `name`.
    #[must_use]
    pub fn is(&self, name: &str) -> bool {
        match self {
            Self::Named(own) => own == name,
            Self::Unnamed(_) => false,
        }
    }
}

/// A thread in a hand-off's line, as its name is shown.
impl serde::Serialize for ThreadName {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl std::fmt::Display for ThreadName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Named(name) => f.write_str(name),
            Self::Unnamed(id) => write!(f, "an unnamed thread, {id:?}"),
        }
    }
}

/// A thread of Core's that Core cannot trust any more, as its
/// `ReleaseHeldKeys` carries it: Core ends on the restart path
/// (`docs/design/containment.md`, section 1.1).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub enum Lost {
    /// This thread panicked.
    Panicked {
        /// The thread.
        thread: ThreadName,
    },
    /// The GUI's loop, on the process's main thread, ended without being
    /// asked, as on a `WM_QUIT` another program posted
    /// (`docs/design/shell-tray-and-sounds.md`, section 4.6).
    GuiLoopEnded,
}

/// Why Core's loop stopped (`docs/design/guardian.md`, section 2.2), handed
/// with the reducer to Core's end.
#[derive(Debug)]
pub enum Ended {
    /// A wait of Core's port failed, or the shell I/O thread's, which fails
    /// it.
    WaitFailed(std::io::Error),
    /// Another thread's `ReleaseHeldKeys` was taken.
    Released(Lost),
    /// A panic on Core's thread unwound out of the loop.
    Panicked(Box<dyn Any + Send>),
}

/// Runs Core's loop on this thread: first `Input::Time` at the start, which
/// brings out the effects `Reducer::new` queued, the listener's launch
/// among them; then, for each thing a wait brings, `Input::Time` first when
/// the reducer's next wake is due, then what it brought. Returns only when a
/// wait fails or a lost thread's `ReleaseHeldKeys` is taken.
pub fn serve<D: Steps, S: Shell>(reducer: &mut D, shell: &mut S) -> Ended {
    steps(reducer, shell, vec![Input::Time]);
    loop {
        let woken = match shell.wait(reducer.next_due()) {
            Ok(woken) => woken,
            Err(error) => return Ended::WaitFailed(error),
        };
        for woken in woken {
            if reducer
                .next_due()
                .is_some_and(|due| due.at() <= shell.now())
            {
                // A step of the reducer's own timer, told in the recording
                // from a wake that steps nothing (`docs/design/recording.md`,
                // section 3.5).
                verbatim_recording::recorder::get().due();
                steps(reducer, shell, vec![Input::Time]);
            }
            match shell.take(woken, reducer) {
                Taken::Inputs(inputs) => steps(reducer, shell, inputs),
                Taken::Release(lost) => return Ended::Released(lost),
            }
        }
    }
}

/// Serves `reducer` until a wait fails, another thread's panic is taken or
/// a panic on this thread unwinds out of the loop, then hands why with the
/// reducer to `end`, which takes it by value, so no step can follow it:
/// Core's end ends the process there, so no live child's open pipe is
/// dropped and taken for a stray (`verbatim_core_rewrite::Open`).
pub fn serve_to_end<D: Steps, S: Shell, R>(
    mut reducer: D,
    shell: &mut S,
    end: impl FnOnce(Ended, D) -> R,
) -> R {
    // The reducer and the shell are not used again after a panic but to be
    // handed to the end, which trusts nothing of their state.
    let served = std::panic::catch_unwind(AssertUnwindSafe(|| serve(&mut reducer, shell)));
    let ended = served.unwrap_or_else(Ended::Panicked);
    end(ended, reducer)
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
