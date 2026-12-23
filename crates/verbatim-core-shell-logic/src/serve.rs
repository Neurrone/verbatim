//! Core's loop, the shell's neutral half that the live shell and the replay
//! both run: the wait, each input's take, which gives its [`Turn`], the
//! check of the reducer's due by the turn's time, and the steps, each step's
//! effects applied in order. What it takes and applies through is a
//! [`Shell`], whose one implementation is over [`Outside`]; the order is this
//! module's alone.

use std::any::Any;
use std::collections::VecDeque;
use std::convert::Infallible;
use std::panic::AssertUnwindSafe;

use verbatim_core_rewrite::commands;
use verbatim_core_rewrite::{
    Committed, Effect, Input, Leaving, QueueReport, Reducer, Saved, Spent, Status, Unsaved, Wake,
};
use verbatim_input::HookedKey;
use verbatim_model::synth::Unstarted;
use verbatim_model::{HookForeground, TraceId};
use verbatim_protocol::peer::Time;
use verbatim_windows_calls::api::carrier::AfterTurns;
use verbatim_windows_calls::api::{
    CoreStop, Halt, Hands, Injected, LiveTurns, Opened, Over, Sends, ShellApi, Turn, Turns,
    Untaken, Witnessed,
};

use crate::act::Act;
use crate::inbox::Waking;
use crate::outside::Outside;
use crate::{effects, items};

/// What steps Core: its reducer.
pub trait Steps {
    /// Takes `input` at the turn's next time, and says what to do, in
    /// order, with that time. It takes the turn and no time, since a
    /// [`Time`] can be made anywhere:
    ///
    /// ```compile_fail,E0308
    /// use verbatim_core_shell_logic::serve::Steps;
    /// fn at_a_time(reducer: &mut verbatim_core_rewrite::Reducer) {
    ///     let now = verbatim_protocol::peer::Time(1);
    ///     let _ = Steps::step(reducer, verbatim_core_rewrite::Input::Time, now);
    /// }
    /// ```
    ///
    /// # Errors
    ///
    /// Only a replayed step, when its turn holds no clock read for it.
    fn step<T: Turns>(
        &mut self,
        input: Input,
        turn: &mut Turn<'_, T>,
    ) -> Result<(Vec<Effect>, Time), T::Miss>;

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
    fn step<T: Turns>(
        &mut self,
        input: Input,
        turn: &mut Turn<'_, T>,
    ) -> Result<(Vec<Effect>, Time), T::Miss> {
        let now = Time(turn.next_time()?);
        Ok((Self::step(self, input, now), now))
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

/// What Core's loop takes and applies through: the shared bodies
/// ([`items::take`] and [`effects::apply`]) over a side's [`Outside`]. It is
/// sealed, so that neither the live shell nor the replay can take an item or
/// apply an effect by a rule of its own:
///
/// ```compile_fail,E0277
/// use verbatim_core_rewrite::{Effect, Input};
/// use verbatim_core_shell_logic::serve::{Shell, Steps, Taken};
/// use verbatim_windows_calls::api::{Hands, Sends};
/// struct Own;
/// impl Shell for Own {
///     type Woken = ();
///     type Exited = ();
///     fn publish(&mut self, _: Option<verbatim_model::HookForeground>, _: &impl Hands) {}
///     fn apply(
///         &mut self,
///         _: Effect,
///         _: verbatim_protocol::peer::Time,
///         _: &impl Sends,
///         _: &mut Vec<Input>,
///     ) -> Result<(), ()> {
///         Ok(())
///     }
///     fn take<D: Steps>(&mut self, (): (), _: &D, _: &impl Sends) -> Result<Taken, ()> {
///         Ok(Taken::Inputs(Vec::new()))
///     }
/// }
/// ```
pub trait Shell: sealed::Sealed {
    /// One item a wait brought, as its `take` line writes it.
    type Woken: serde::Serialize;

    /// What ends the loop inside a turn: Core's exit as asked
    /// ([`ExitAsked`]), which a live shell carries out once the turn has
    /// closed, and in the replay also a read that missed.
    type Exited;

    /// Publishes the keyboard hook's view after a step, before that
    /// step's effects are applied, if the hook does not have it: written by
    /// `by`, the step's turn, and then stored for the hook by the live shell,
    /// and in the replay as what its next one is compared with.
    fn publish(&mut self, view: Option<HookForeground>, by: &impl Hands);

    /// Applies one effect of the step made at `now`, what it hands on to
    /// other threads by `by`, the step's turn. An effect whose result
    /// is known at once puts its input on `inline`, to be stepped after the
    /// rest of its list.
    ///
    /// # Errors
    ///
    /// The effect is Core's exit, or a replayed call missed: each ends the
    /// loop.
    fn apply(
        &mut self,
        effect: Effect,
        now: Time,
        by: &impl Sends,
        inline: &mut Vec<Input>,
    ) -> Result<(), Self::Exited>;

    /// What an item a wait brought comes to for the reducer, just
    /// before it is stepped, so that the shell's records move with the
    /// reducer's, and a key is resolved against `reducer`'s records as
    /// they are then ([`Steps::key`]); what that hands on to other threads,
    /// by `by`, its turn.
    ///
    /// # Errors
    ///
    /// Core's end there: a replayed read missed, or a fault ended Core.
    fn take<D: Steps>(
        &mut self,
        woken: Self::Woken,
        reducer: &D,
        by: &impl Sends,
    ) -> Result<Taken, Self::Exited>;
}

mod sealed {
    /// What keeps [`super::Shell`] to its one implementation.
    pub trait Sealed {}

    impl<O: crate::outside::Outside> Sealed for O {}
}

impl<O: Outside> Shell for O {
    type Woken = Waking<O::Parts>;
    type Exited = O::Exited;

    fn publish(&mut self, view: Option<HookForeground>, by: &impl Hands) {
        self.stepped();
        if self.published() != view {
            let line = Act::HookView(view).told(by);
            Outside::publish(self, view, line);
        }
    }

    fn apply(
        &mut self,
        effect: Effect,
        now: Time,
        by: &impl Sends,
        inline: &mut Vec<Input>,
    ) -> Result<(), O::Exited> {
        effects::apply(self, effect, now, by, inline)
    }

    fn take<D: Steps>(
        &mut self,
        woken: Waking<O::Parts>,
        reducer: &D,
        by: &impl Sends,
    ) -> Result<Taken, O::Exited> {
        items::take(self, woken, reducer, by)
    }
}

/// A shell that waits for its wakes itself: the live shell. The replay is
/// woken by its recording, a [`turn`] at a time, and has no wait.
pub trait Waits: Shell {
    /// Between two turns, before the wait, with the reducer quiet if any
    /// step left it so: the live shell writes Core's root part there when
    /// one is due (`docs/design/trace.md`, "3. Checkpoints").
    fn between<D: Steps>(&mut self, reducer: &D);

    /// Waits until something comes, or `due`, the reducer's next wake,
    /// comes: a sleep's on a high-resolution timer. What it gives is not
    /// taken yet, so a wait writes no line of it.
    ///
    /// # Errors
    ///
    /// The error of a wait that failed, which ends Core.
    fn wait(&mut self, due: Option<Wake>) -> std::io::Result<Untaken<Self::Woken>>;
}

/// What a thing a wait brought comes to: inputs to step, or what ends Core,
/// a thread of its own lost or no synthesizer, which Core's loop takes between
/// turns as a shell command, never as an input of the reducer's (ADR 0010,
/// "The guardian").
#[derive(Debug)]
pub enum Taken {
    /// Inputs to step, in order.
    Inputs(Vec<Input>),
    /// Another thread of Core's is lost and asks Core to release its held
    /// keys and end.
    Release(Lost),
    /// No synthesizer could be started, each with why.
    NoSpeech(Vec<Unstarted>),
}

/// A thread, as a panic names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThreadName {
    /// A thread given this name.
    Named(String),
    /// A thread given no name, such as one a dependency started, by its id
    /// as Rust shows it.
    Unnamed(String),
}

/// A thread in a hand-off's line, as its name is shown.
impl serde::Serialize for ThreadName {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

/// Read back from a hand-off's line by the replay, as shown there.
impl<'de> serde::Deserialize<'de> for ThreadName {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer).map(Self::Named)
    }
}

impl std::fmt::Display for ThreadName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Named(name) => f.write_str(name),
            Self::Unnamed(id) => write!(f, "an unnamed thread, {id}"),
        }
    }
}

/// A thread of Core's that Core cannot trust any more, as its
/// `ReleaseHeldKeys` carries it: Core ends on the restart path.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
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

/// Core's exit, as its last step asked it. It ends the loop, and is carried
/// out once the turn that asked it has closed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ExitAsked {
    /// How Core leaves.
    pub leaving: Leaving,
    /// The trace of its farewell.
    pub trace: TraceId,
}

/// No live read misses.
impl From<Infallible> for ExitAsked {
    fn from(never: Infallible) -> Self {
        match never {}
    }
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
    /// No synthesizer could be started, each with why.
    NoSpeech(Vec<Unstarted>),
    /// A panic on Core's thread unwound out of the loop.
    Panicked(Box<dyn Any + Send>),
    /// Core exits ([`Shell::Exited`]).
    Exited(X),
}

impl<X> Ended<X> {
    /// Why, as the `over` line of Core's thread says it.
    const fn over(&self) -> Over {
        match self {
            Self::WaitFailed(_) => Over::Stopped(CoreStop::WaitFailed),
            Self::Released(Lost::Panicked { .. }) => Over::Stopped(CoreStop::ThreadLost),
            Self::Released(Lost::GuiLoopEnded) => Over::Stopped(CoreStop::GuiEnded),
            Self::NoSpeech(_) => Over::Stopped(CoreStop::NoSpeech),
            Self::Panicked(_) => Over::Stopped(CoreStop::Panicked),
            Self::Exited(_) => Over::Exit,
        }
    }
}

impl Ended<ExitAsked> {
    /// Ends the thread's `turns`, whose `over` line says why, and has `leave`
    /// carry out Core's exit, where the loop ended by one, which ends the
    /// process; gives any other end, that of a panic in `leave` among them,
    /// which ends Core as one in its loop does.
    pub fn leaving<A>(
        self,
        turns: LiveTurns<A>,
        leave: impl FnOnce(ExitAsked, AfterTurns) -> Infallible,
    ) -> Ended<Infallible> {
        let after = turns.over(&self.over());
        match self {
            Self::WaitFailed(error) => Ended::WaitFailed(error),
            Self::Released(lost) => Ended::Released(lost),
            Self::NoSpeech(tried) => Ended::NoSpeech(tried),
            Self::Panicked(panic) => Ended::Panicked(panic),
            // What `leave` borrows is not used again after a panic but to end
            // the process.
            Self::Exited(asked) => {
                match std::panic::catch_unwind(AssertUnwindSafe(|| leave(asked, after))) {
                    Ok(never) => match never {},
                    Err(panic) => Ended::Panicked(panic),
                }
            }
        }
    }
}

/// Why a [`turn`] stopped the loop.
#[derive(Debug)]
pub enum Stop<X> {
    /// Another thread's `ReleaseHeldKeys` was taken.
    Released(Lost),
    /// No synthesizer could be started, each with why.
    NoSpeech(Vec<Unstarted>),
    /// Core exits ([`Shell::Exited`]).
    Exited(X),
}

impl<X> From<Stop<X>> for Ended<X> {
    fn from(stop: Stop<X>) -> Self {
        match stop {
            Stop::Released(lost) => Self::Released(lost),
            Stop::NoSpeech(tried) => Self::NoSpeech(tried),
            Stop::Exited(exited) => Self::Exited(exited),
        }
    }
}

/// Runs Core's loop on this thread: first [`begin`] in `start`, the turn of
/// Core's start, then, for each wait, a [`turn`] with what it brought.
/// Returns only when a wait fails, a lost thread's `ReleaseHeldKeys` or the
/// word that no synthesizer runs is taken, or Core exits.
pub fn serve<D: Steps, S: Waits, T: Turns>(
    reducer: &mut D,
    shell: &mut S,
    mut start: Turn<'_, T>,
) -> Ended<S::Exited>
where
    S::Exited: From<T::Miss>,
{
    if let Err(exited) = begin(reducer, shell, &mut start) {
        return Ended::Exited(exited);
    }
    let turns = start.end();
    loop {
        shell.between(reducer);
        let woken = match shell.wait(reducer.next_due()) {
            Ok(woken) => woken,
            Err(error) => {
                return match Halt::Wait(&error).open(turns) {
                    Ok(()) => Ended::WaitFailed(error),
                    Err(miss) => Ended::Exited(S::Exited::from(miss)),
                };
            }
        };
        if let Err(stop) = turn(reducer, shell, turns, woken) {
            return stop.into();
        }
    }
}

/// The loop's start: `Input::Time`, which brings out the effects
/// `Reducer::new` queued, the listener's launch among them.
///
/// # Errors
///
/// Core exited, or a replayed read missed.
pub fn begin<D: Steps, S: Shell, T: Turns>(
    reducer: &mut D,
    shell: &mut S,
    start: &mut Turn<'_, T>,
) -> Result<(), S::Exited>
where
    S::Exited: From<T::Miss>,
{
    steps(reducer, shell, start, vec![Input::Time])
}

/// Takes and steps what a wait brought, one item at a time: each is opened
/// only once the one before it was stepped, and `Input::Time` comes first
/// when the reducer's next wake had come by the time it was taken. A wake
/// of the reducer's own timer is `Input::Time` alone, and nothing when it
/// came early.
///
/// # Errors
///
/// A lost thread's `ReleaseHeldKeys` or the word that no synthesizer runs was
/// taken, Core exited, or a replayed read missed.
pub fn turn<D: Steps, S: Shell, T: Turns>(
    reducer: &mut D,
    shell: &mut S,
    turns: &mut T,
    mut woken: Untaken<S::Woken>,
) -> Result<(), Stop<S::Exited>>
where
    S::Exited: From<T::Miss>,
{
    let missed = |miss: T::Miss| Stop::Exited(S::Exited::from(miss));
    while let Some(opened) = woken.open(turns).map_err(missed)? {
        match opened {
            Opened::Timer(mut turn) => {
                steps(reducer, shell, &mut turn, vec![Input::Time]).map_err(Stop::Exited)?;
            }
            Opened::Item(item, mut turn) => {
                let due = reducer.next_due().map(|due| due.at().0);
                if turn.came(due).map_err(missed)? {
                    steps(reducer, shell, &mut turn, vec![Input::Time]).map_err(Stop::Exited)?;
                }
                match shell.take(item, reducer, &turn).map_err(Stop::Exited)? {
                    Taken::Inputs(inputs) => {
                        steps(reducer, shell, &mut turn, inputs).map_err(Stop::Exited)?;
                    }
                    Taken::Release(lost) => return Err(Stop::Released(lost)),
                    Taken::NoSpeech(tried) => return Err(Stop::NoSpeech(tried)),
                }
            }
        }
    }
    Ok(())
}

/// Core's end's first part, live and replayed, once its loop stopped for a
/// lost thread, a panic of its own, a failed wait or want of a synthesizer: its
/// unsent keys sent, in order, with one `SendInput`, none when a panic tore them. `sending` hears
/// how many before they go. Gives its records back, to be held until the
/// process ends, with what the send came to, where one was made.
pub fn send_unsent<A: ShellApi + Witnessed>(
    acts: &mut A,
    reducer: Reducer,
    sending: impl FnOnce(usize),
) -> (Option<Result<Injected, A::Miss>>, Spent) {
    let (keys, spent) = reducer.into_unsent_keys();
    if keys.is_empty() {
        return (None, spent);
    }
    sending(keys.len());
    (Some(acts.send_keys(&keys)), spent)
}

/// Serves `reducer` until Core exits, a wait fails, another thread's panic or
/// the word that no synthesizer runs is taken, or a panic on this thread
/// unwinds out of the loop, then gives why,
/// its last turn closed, with the reducer. Core's end holds the reducer until
/// the process ends, so no live child's open pipe is dropped and taken for a
/// stray (`verbatim_core_rewrite::Open`).
#[must_use = "Core's end holds the reducer until its process ends"]
pub fn serve_to_end<D: Steps, S: Waits, T: Turns>(
    mut reducer: D,
    shell: &mut S,
    start: Turn<'_, T>,
) -> (Ended<S::Exited>, D)
where
    S::Exited: From<T::Miss>,
{
    // The reducer and the shell are not used again after a panic but to be
    // handed to the end, which trusts nothing of their state.
    let served = std::panic::catch_unwind(AssertUnwindSafe(|| serve(&mut reducer, shell, start)));
    (served.unwrap_or_else(Ended::Panicked), reducer)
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
pub fn steps<D: Steps, S: Shell, T: Turns>(
    reducer: &mut D,
    shell: &mut S,
    turn: &mut Turn<'_, T>,
    inputs: Vec<Input>,
) -> Result<(), S::Exited>
where
    S::Exited: From<T::Miss>,
{
    let mut queue = VecDeque::from(inputs);
    while let Some(input) = queue.pop_front() {
        let (effects, now) = reducer.step(input, turn)?;
        shell.publish(reducer.hook_view(), &*turn);
        let mut inline = Vec::new();
        for effect in effects {
            shell.apply(effect, now, &*turn, &mut inline)?;
        }
        queue.extend(inline);
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests;
