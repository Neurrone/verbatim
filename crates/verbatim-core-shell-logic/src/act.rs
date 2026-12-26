//! What Core's thread has done outside its own thread that no other line of
//! its log holds: a launch asked, a child's pipe closed, its process ended, a
//! program watched and no longer watched, the view and the table the keyboard hook
//! has and its stop, and the settings file saved. Each is written as a hand-off, in a
//! `send` line of the turn that does it, just before it is done, so that the replay
//! holds the one its own Core makes against it: one that differs, is extra or is
//! missing is listed. No thread takes one, so no `take` names its line. An event
//! reported is written alike, by the renderer that decides its sound
//! (`verbatim_speech::Renderer::event`).

use verbatim_config::Settings;
use verbatim_core_rewrite::ChildKind;
use verbatim_input::HookTable;
use verbatim_model::HookForeground;
use verbatim_protocol::peer::end::EndWhy;
use verbatim_protocol::peer::{PeerGeneration, ProcessRun};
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
    /// The keyboard hook is given this view, another than it had.
    HookView(Option<HookForeground>),
    /// The keyboard hook is to decide keys with this table, whole: the one it
    /// is installed with, or one in place of it.
    HookTable(HookTable),
    /// The keyboard hook is to stop, so that a key pressed as Core quits reaches
    /// the application.
    StopKeys,
    /// The exit of this program is to be watched for.
    Watch(ProcessRun),
    /// The exit of this program is watched for no more, since Core takes it.
    Unwatch(ProcessRun),
}

/// That an act's line is written: only [`Act::told`] and [`saving`] make one, and each method
/// of [`Outside`](crate::outside::Outside) that does an act takes it.
#[derive(Debug)]
pub struct Acted(());

impl HandOff for Act {
    fn route(&self) -> Route {
        match self {
            Self::Launch { .. } => Route::CoreToLauncher,
            Self::ClosePipe(_) | Self::EndChild { .. } => Route::CoreEndsChild,
            Self::HookView(_) | Self::HookTable(_) | Self::StopKeys => Route::CoreToHook,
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

/// The settings file Core saves, whole: an act of its own, since it borrows
/// what [`Act`] would copy.
#[derive(Debug, serde::Serialize)]
#[serde(transparent)]
struct Saving<'a>(&'a Settings);

impl HandOff for Saving<'_> {
    fn route(&self) -> Route {
        Route::CoreToSaver
    }
}

/// Writes by `by`, the turn that is to do it, that `settings` are to be saved.
pub(crate) fn saving(settings: &Settings, by: &impl Hands) -> Acted {
    let _ = by.send(Saving(settings));
    Acted(())
}
