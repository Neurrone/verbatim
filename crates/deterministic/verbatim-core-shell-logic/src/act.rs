//! Core's acts outside its own thread as their lines are written: a hand-off's
//! `send` line, in the turn that does the act and just before it is done
//! ([`Acted`]). An act that is only handed on is a [`ShellAct`], whose route is said
//! here ([`ShellActLine`]) and which [`Outside::act`](crate::outside::Outside::act) does;
//! the shared bodies make one themselves, the end of a strayed child. The two
//! whose doing the shared bodies must know of, and the one that Core's reducer must not
//! make, are [`OwnAct`]s. An event reported is
//! written alike, by the renderer that decides its sound
//! (`verbatim_speech::Renderer::event`).

use verbatim_core::ShellAct;
use verbatim_input::ToHook;
use verbatim_protocol::peer::{PeerGeneration, ProcessRun};
use verbatim_windows_calls::api::route::Route;
use verbatim_windows_calls::api::{HandOff, Hands, Stamp, Stamped};

/// The line of an act with a method of its own in
/// [`Outside`](crate::outside::Outside).
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub enum OwnAct {
    /// The pipe of the child of this generation is to be closed, which ends an
    /// application's reader: written of one with no open pipe too, whose close is
    /// a defect, so the shared body needs its answer.
    ClosePipe(PeerGeneration),
    /// This run's exit is watched for no more, since Core takes it. Made as the exit is
    /// taken and nowhere else: of a run still watched, the exit would be lost.
    Unwatch(ProcessRun),
    /// The keyboard hook is to be told this, whose line is its own. The view and the
    /// table it was last given are read back by the shared bodies.
    #[serde(untagged)]
    Hook(ToHook),
}

impl HandOff for OwnAct {
    fn route(&self) -> Route {
        match self {
            Self::ClosePipe(_) => Route::CoreEndsChild,
            Self::Unwatch(_) => Route::CoreWatches,
            Self::Hook(_) => Route::CoreToHook,
        }
    }
}

/// The line of a [`ShellAct`], which is the act as Core serializes it, on the route
/// to the thread that does it.
#[derive(Debug, serde::Serialize)]
#[serde(transparent)]
pub struct ShellActLine<'a>(pub &'a ShellAct);

impl HandOff for ShellActLine<'_> {
    fn route(&self) -> Route {
        match self.0 {
            ShellAct::Launch { .. } => Route::CoreToLauncher,
            ShellAct::ReadModules(_) => Route::CoreToLoader,
            ShellAct::Work(_) => Route::CoreToHeldWork,
            ShellAct::EndChild { .. } => Route::CoreEndsChild,
            ShellAct::Watch(_) => Route::CoreWatches,
            ShellAct::Gui(_) => Route::CoreToGui,
            ShellAct::Save(_) => Route::CoreToSaver,
            ShellAct::Audio(_) => Route::CoreToAudio,
        }
    }
}

/// An act whose line is written: only this crate makes one, as it writes the line,
/// and whatever does the act takes the act out of it.
#[derive(Debug)]
pub struct Acted<A> {
    act: A,
    line: Written,
}

/// That a line of an act's is written, kept once the act is taken out of its
/// [`Acted`].
#[derive(Debug)]
pub struct Written(Stamped<()>);

impl Written {
    /// The stamp of its line.
    #[must_use]
    pub const fn stamp(&self) -> Stamp {
        self.0.stamp()
    }

    /// `item`, the act's own, as what its line hands on, for the thread that takes it.
    pub fn hands<T>(self, item: T) -> Stamped<T> {
        self.0.map(|()| item)
    }
}

impl<A> Acted<A> {
    /// The act, to be done, and its line.
    pub fn into_parts(self) -> (A, Written) {
        (self.act, self.line)
    }
}

/// Writes `line` of `act` by `by`, the turn that is to do it.
fn written<A>(act: A, line: impl HandOff, by: &impl Hands) -> Acted<A> {
    // Its line is all that is made of it: no channel carries it.
    let line = Written(by.send(line).map(drop));
    Acted { act, line }
}

/// `act`, its line written by `by`.
pub(crate) fn told(act: ShellAct, by: &impl Hands) -> Acted<ShellAct> {
    let line = Written(by.send(ShellActLine(&act)).map(drop));
    Acted { act, line }
}

/// The close of the pipe of the child of `generation`, its line written by `by`.
pub(crate) fn closing(generation: PeerGeneration, by: &impl Hands) -> Acted<PeerGeneration> {
    written(generation, OwnAct::ClosePipe(generation), by)
}

/// The end of the watch of `run`, whose exit is taken, its line written by `by`.
pub(crate) fn unwatching(run: ProcessRun, by: &impl Hands) -> Acted<ProcessRun> {
    written(run, OwnAct::Unwatch(run), by)
}

/// What the keyboard hook is to be told, its line written by `by`.
pub(crate) fn hooking(told: ToHook, by: &impl Hands) -> Acted<ToHook> {
    written(told.clone(), OwnAct::Hook(told), by)
}
