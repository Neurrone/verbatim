//! Core's loop, the shell's neutral half that the live shell and the replay
//! both run: the wait, the check of the reducer's due
//! before each thing a wait brought, its take, and the steps, each step's
//! effects applied in order. What a shell waits on, takes and applies is
//! its own ([`Shell`]); the order is this module's alone.

use std::any::Any;
use std::collections::VecDeque;
use std::panic::AssertUnwindSafe;

use verbatim_core_rewrite::commands;
use verbatim_core_rewrite::{
    Committed, Effect, Input, QueueReport, Reducer, Saved, Status, Unsaved, Wake,
};
use verbatim_input::HookedKey;
use verbatim_model::HookForeground;
use verbatim_protocol::peer::Time;

/// What steps Core: its reducer.
pub trait Steps {
    /// Takes `input` at `now`, and says what to do, in order.
    fn step(&mut self, input: Input, now: Time) -> Vec<Effect>;

    /// When it is next to step `Input::Time`, and whether that ends a
    /// job's sleep: the one record of its wake, read after each step, never
    /// copied.
    fn next_due(&self) -> Option<Wake>;

    /// The keyboard hook's view of the window in front, derived from its
    /// records as they are now: read after each step, never copied, as
    /// [`Steps::next_due`] is.
    fn hook_view(&self) -> Option<HookForeground>;

    /// What a key the keyboard hook decided comes to in inputs, its gesture
    /// resolved against the records as they are now, when the key is taken
    /// to be stepped next (ADR 0003, "Keys and commands").
    fn key(&self, hooked: &HookedKey) -> Vec<Input>;

    /// Its status, read from its records as they are now, between two
    /// steps, for the control plane.
    fn status(&self) -> Status;

    /// Its committed focus, read the same way, for the control plane.
    fn focus_report(&self) -> Committed;

    /// Its queue, read the same way, for the control plane.
    fn queue_report(&self) -> QueueReport;

    /// Its saved form, given only at a quiet turn ([`Reducer::quiet`]):
    /// none while a job or a request a closure awaits is under way. Only
    /// the live shell asks, between turns ([`Waits::between`]), so the
    /// replay decides no checkpoint.
    fn saved(&self) -> Option<Result<Saved, Unsaved>>;
}

impl Steps for Reducer {
    fn step(&mut self, input: Input, now: Time) -> Vec<Effect> {
        Self::step(self, input, now)
    }

    fn next_due(&self) -> Option<Wake> {
        Self::next_due(self)
    }

    fn hook_view(&self) -> Option<HookForeground> {
        Self::hook_view(self)
    }

    fn key(&self, hooked: &HookedKey) -> Vec<Input> {
        verbatim_core_rewrite::hooked(&self.core(), hooked, commands::resolve)
    }

    fn status(&self) -> Status {
        Self::status(self)
    }

    fn focus_report(&self) -> Committed {
        Self::focus_report(self)
    }

    fn queue_report(&self) -> QueueReport {
        Self::queue_report(self)
    }

    fn saved(&self) -> Option<Result<Saved, Unsaved>> {
        let quiet = self.quiet().ok()?;
        Some(self.core().save(quiet))
    }
}

/// What Core's loop waits on and applies effects through: Core's shell,
/// live or replayed.
pub trait Shell {
    /// One thing a wait brought, taken in turn.
    type Woken;

    /// What an exit ends the loop with: nothing a live shell gives, since
    /// its exit ends the process ([`std::convert::Infallible`]), and the
    /// replay's end of Core's run.
    type Exited;

    /// The run's time now, through the shell's clock (`ClockApi`).
    fn now(&mut self) -> Time;

    /// Tells that the reducer's own timer is stepped, from a check that
    /// found it due: the recording's `due` line.
    fn due(&mut self);

    /// Publishes the keyboard hook's view after a step, before that
    /// step's effects are applied: the live shell stores it for the hook,
    /// and the replay, whose key records carry the view each key was
    /// decided by, does nothing.
    fn publish(&mut self, view: Option<HookForeground>);

    /// Applies one effect. An effect whose result is known at once puts its
    /// input on `inline`, to be stepped after the rest of its list.
    ///
    /// # Errors
    ///
    /// The effect is Core's exit, which ends the loop.
    fn apply(&mut self, effect: Effect, inline: &mut Vec<Input>) -> Result<(), Self::Exited>;

    /// What a thing a wait brought comes to for the reducer, taken just
    /// before it is stepped, so that the shell's records move with the
    /// reducer's, and a key is resolved against `reducer`'s records as
    /// they are then ([`Steps::key`]).
    fn take<D: Steps>(&mut self, woken: Self::Woken, reducer: &D) -> Taken;
}

/// A shell that waits for its wakes itself: the live shell. The replay is
/// woken by its recording, a [`turn`] at a time, and has no wait.
pub trait Waits: Shell {
    /// Between two turns, before the wait, with the reducer quiet if any
    /// step left it so: the live shell writes Core's root part there when
    /// one is due (`docs/design/trace.md`, "3. Checkpoints").
    fn between<D: Steps>(&mut self, reducer: &D);

    /// Waits until something comes, or `due`, the reducer's next wake, has
    /// come: a sleep's on a high-resolution timer.
    ///
    /// # Errors
    ///
    /// The error of a wait that failed, which ends Core.
    fn wait(&mut self, due: Option<Wake>) -> std::io::Result<Vec<Self::Woken>>;
}

/// What a thing a wait brought comes to: inputs to step, or a thread of
/// Core's lost, which Core's loop takes between turns as a shell command,
/// never as an input of the reducer's (ADR 0010, "The guardian").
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
/// `ReleaseHeldKeys` carries it: Core ends on the restart path.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub enum Lost {
    /// This thread panicked.
    Panicked {
        /// The thread.
        thread: ThreadName,
    },
    /// The GUI's loop, on the process's main thread, ended without being
    /// asked, as on a `WM_QUIT` another program posted
    /// (ADR 0007, "The rewrite").
    GuiLoopEnded,
}

/// Why Core's loop stopped (ADR 0010, "The guardian"), handed
/// with the reducer to Core's end.
#[derive(Debug)]
pub enum Ended<X> {
    /// A wait of Core's port failed, or the shell I/O thread's, which fails
    /// it.
    WaitFailed(std::io::Error),
    /// Another thread's `ReleaseHeldKeys` was taken.
    Released(Lost),
    /// A panic on Core's thread unwound out of the loop.
    Panicked(Box<dyn Any + Send>),
    /// Core exited, in a shell whose exit returns ([`Shell::Exited`]).
    Exited(X),
}

/// Why a [`turn`] stopped the loop.
#[derive(Debug)]
pub enum Stop<X> {
    /// Another thread's `ReleaseHeldKeys` was taken.
    Released(Lost),
    /// Core exited, in a shell whose exit returns ([`Shell::Exited`]).
    Exited(X),
}

impl<X> From<Stop<X>> for Ended<X> {
    fn from(stop: Stop<X>) -> Self {
        match stop {
            Stop::Released(lost) => Self::Released(lost),
            Stop::Exited(exited) => Self::Exited(exited),
        }
    }
}

/// Runs Core's loop on this thread: first [`begin`], then, for each wait,
/// a [`turn`] with what it brought. Returns only when a wait fails, a lost
/// thread's `ReleaseHeldKeys` is taken or Core exits in a shell whose exit
/// returns.
pub fn serve<D: Steps, S: Waits>(reducer: &mut D, shell: &mut S) -> Ended<S::Exited> {
    if let Err(exited) = begin(reducer, shell) {
        return Ended::Exited(exited);
    }
    loop {
        shell.between(reducer);
        let woken = match shell.wait(reducer.next_due()) {
            Ok(woken) => woken,
            Err(error) => return Ended::WaitFailed(error),
        };
        if let Err(stop) = turn(reducer, shell, woken) {
            return stop.into();
        }
    }
}

/// The loop's start: `Input::Time`, which brings out the effects
/// `Reducer::new` queued, the listener's launch among them.
///
/// # Errors
///
/// Core exited.
pub fn begin<D: Steps, S: Shell>(reducer: &mut D, shell: &mut S) -> Result<(), S::Exited> {
    steps(reducer, shell, vec![Input::Time])
}

/// One turn: for each thing a wait brought, `Input::Time` first when the
/// reducer's next wake is due, then what it brought.
///
/// # Errors
///
/// A lost thread's `ReleaseHeldKeys` was taken, or Core exited.
pub fn turn<D: Steps, S: Shell>(
    reducer: &mut D,
    shell: &mut S,
    woken: Vec<S::Woken>,
) -> Result<(), Stop<S::Exited>> {
    for woken in woken {
        check(reducer, shell)?;
        take(reducer, shell, woken)?;
    }
    Ok(())
}

/// A turn's check of the reducer's own timer: `Input::Time` when its next
/// wake is due. Apart from [`take`] for the replay, whose recorded `due`
/// line makes the check of the message taken next.
///
/// # Errors
///
/// Core exited.
pub fn check<D: Steps, S: Shell>(reducer: &mut D, shell: &mut S) -> Result<(), Stop<S::Exited>> {
    if reducer
        .next_due()
        .is_some_and(|due| due.at() <= shell.now())
    {
        shell.due();
        steps(reducer, shell, vec![Input::Time]).map_err(Stop::Exited)?;
    }
    Ok(())
}

/// Takes one thing a wait brought, its check made, and steps what it comes
/// to.
///
/// # Errors
///
/// A lost thread's `ReleaseHeldKeys` was taken, or Core exited.
pub fn take<D: Steps, S: Shell>(
    reducer: &mut D,
    shell: &mut S,
    woken: S::Woken,
) -> Result<(), Stop<S::Exited>> {
    match shell.take(woken, reducer) {
        Taken::Inputs(inputs) => steps(reducer, shell, inputs).map_err(Stop::Exited),
        Taken::Release(lost) => Err(Stop::Released(lost)),
    }
}

/// Serves `reducer` until a wait fails, another thread's panic is taken or
/// a panic on this thread unwinds out of the loop, then hands why with the
/// reducer to `end`, which takes it by value, so no step can follow it:
/// Core's end ends the process there, so no live child's open pipe is
/// dropped and taken for a stray (`verbatim_core_rewrite::Open`).
pub fn serve_to_end<D: Steps, S: Waits, R>(
    mut reducer: D,
    shell: &mut S,
    end: impl FnOnce(Ended<S::Exited>, D) -> R,
) -> R {
    // The reducer and the shell are not used again after a panic but to be
    // handed to the end, which trusts nothing of their state.
    let served = std::panic::catch_unwind(AssertUnwindSafe(|| serve(&mut reducer, shell)));
    let ended = served.unwrap_or_else(Ended::Panicked);
    end(ended, reducer)
}

/// Steps `inputs` in order, publishing the hook's view after each step and
/// before its effects, as the old app did, then applying each step's
/// effects in order. The
/// inputs an effect gives at once are stepped only after the whole list
/// that made them, in the order made, each one's own effects applied the
/// same way, so that no job's effects come between two of an earlier
/// step's.
/// An exit ends the steps: no effect after it is applied.
///
/// # Errors
///
/// Core exited.
pub fn steps<D: Steps, S: Shell>(
    reducer: &mut D,
    shell: &mut S,
    inputs: Vec<Input>,
) -> Result<(), S::Exited> {
    let mut queue = VecDeque::from(inputs);
    while let Some(input) = queue.pop_front() {
        let now = shell.now();
        let effects = reducer.step(input, now);
        shell.publish(reducer.hook_view());
        let mut inline = Vec::new();
        for effect in effects {
            shell.apply(effect, &mut inline)?;
        }
        queue.extend(inline);
    }
    Ok(())
}

#[cfg(test)]
mod tests;
