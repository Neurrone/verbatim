//! What Core's thread has done outside its own thread that no other line of
//! its log holds: a launch asked, the built-in modules to be read again, a child's pipe closed, its process ended, a
//! program watched and no longer watched, the view and the table the keyboard hook
//! has and its stop, the settings file saved, and what the audio thread is told. Each is written as a hand-off, in a
//! `send` line of the turn that does it, just before it is done, so that the replay
//! holds the one its own Core makes against it: one that differs, is extra or is
//! missing is listed. No thread takes one, so no `take` names its line. An event
//! reported is written alike, by the renderer that decides its sound
//! (`verbatim_speech::Renderer::event`).

use verbatim_config::dialog::WaitingKeep;
use verbatim_config::{AwakeSeconds, Settings};
use verbatim_core::ChildKind;
use verbatim_input::ToHook;
use verbatim_model::OutputDevice;
use verbatim_protocol::peer::end::EndWhy;
use verbatim_protocol::peer::{PeerGeneration, ProcessRun, RequestNumber};
use verbatim_windows_calls::api::route::Route;
use verbatim_windows_calls::api::{HandOff, Hands};

/// One such act.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub enum Act {
    /// A child is to be started, whose launch the launcher answers in an item.
    Launch {
        /// Its generation.
        generation: PeerGeneration,
        /// What it is.
        kind: ChildKind,
    },
    /// The built-in modules are to be read again, which the loader answers in an
    /// item.
    ReadModules,
    /// The process of a child is to be ended, held or not. One that Core's
    /// shell ends because its exit cannot be waited for is no act of these:
    /// its `Unwaited` item says so.
    EndChild {
        /// The child's generation.
        generation: PeerGeneration,
        /// Why it is ended.
        why: EndWhy,
    },
    /// The pipe of the child of this generation is to be closed, which ends an
    /// application's reader: written of one with no open pipe too, whose close is
    /// a defect.
    ClosePipe(PeerGeneration),
    /// The exit of this program is to be watched for.
    Watch(ProcessRun),
    /// The exit of this program is watched for no more, since Core takes it.
    Unwatch(ProcessRun),
    /// The audio thread is to be told this, whose line is its own.
    #[serde(untagged)]
    Audio(ToAudio),
    /// The keyboard hook is to be told this, whose line is its own.
    #[serde(untagged)]
    Hook(ToHook),
}

/// What Core has the audio thread do, outside of what is said and played.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub enum ToAudio {
    /// Play on this device, and answer the request, once.
    OpenDevice {
        /// The request.
        request: RequestNumber,
        /// The device.
        device: OutputDevice,
    },
    /// Keep the device awake this long.
    KeepAwake(AwakeSeconds),
}

/// That an act's line is written: only [`Act::told`] and [`saving`] make one, and each method
/// of [`Outside`](crate::outside::Outside) that does an act takes it.
#[derive(Debug)]
pub struct Acted(());

impl HandOff for Act {
    fn route(&self) -> Route {
        match self {
            Self::Launch { .. } => Route::CoreToLauncher,
            Self::ReadModules => Route::CoreToLoader,
            Self::ClosePipe(_) | Self::EndChild { .. } => Route::CoreEndsChild,
            Self::Audio(_) => Route::CoreToAudio,
            Self::Hook(_) => Route::CoreToHook,
            Self::Watch(_) | Self::Unwatch(_) => Route::CoreWatches,
        }
    }
}

impl Act {
    /// Writes it by `by`, the turn that is to do it.
    pub(crate) fn told(self, by: &impl Hands) -> Acted {
        // Its line is all that is made of it: no channel carries it.
        let _ = by.send(self);
        Acted(())
    }
}

/// The line of a save, whose settings are the file's, whole: an act of its own,
/// since it borrows what [`Act`] would copy. `S` is [`&Settings`](Settings) as it
/// is written, and what a reader of the line reads them as; `K` is the change alike.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
pub enum Saving<S, K = WaitingKeep> {
    /// A save that a change of the settings dialog's, or a command, waits for.
    ForKeep {
        /// What waits.
        keep: K,
        /// What is saved.
        settings: S,
    },
    /// Any other save, whose line is the settings alone.
    Alone(S),
}

impl HandOff for Saving<&Settings, &WaitingKeep> {
    fn route(&self) -> Route {
        Route::CoreToSaver
    }
}

/// Writes by `by`, the turn that is to do it, that `settings` are to be saved, and
/// for which change of the settings dialog's, or command, if any.
pub(crate) fn saving(settings: &Settings, keep: Option<&WaitingKeep>, by: &impl Hands) -> Acted {
    let _ = by.send(match keep {
        Some(keep) => Saving::ForKeep { keep, settings },
        None => Saving::Alone(settings),
    });
    Acted(())
}
