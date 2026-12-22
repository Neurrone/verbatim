//! What Core's thread has done outside its own thread that no other line of
//! its log holds: a launch asked, a child's process ended, a sound played and
//! the view the keyboard hook has. Each is written as a hand-off, in a `send` line of the
//! turn that does it, just before it is done, so that the replay holds the one
//! its own Core makes against it: one that differs, is extra or is missing is
//! listed. No thread takes one, so no `take` names its line.

use verbatim_core_rewrite::ChildKind;
use verbatim_model::{Earcon, HookForeground, TraceId};
use verbatim_protocol::peer::PeerGeneration;
use verbatim_protocol::peer::end::EndWhy;
use verbatim_windows_calls::api::route::Route;
use verbatim_windows_calls::api::{HandOff, Hands};

/// One such act.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize)]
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
    /// A sound is played.
    Sound {
        /// Which.
        earcon: Earcon,
        /// The trace it is of.
        trace: TraceId,
    },
    /// The keyboard hook is given this view, another than it had.
    HookView(Option<HookForeground>),
}

impl HandOff for Act {
    fn route(&self) -> Route {
        match self {
            Self::Launch { .. } => Route::CoreToLauncher,
            Self::EndChild { .. } => Route::CoreEndsChild,
            Self::Sound { .. } => Route::CoreSound,
            Self::HookView(_) => Route::CoreToHook,
        }
    }
}

impl Act {
    /// Writes it by `by`, the turn that is to do it.
    pub(crate) fn told(self, by: &impl Hands) {
        // Its line is all that is made of it: no channel carries it.
        let _ = by.send(self);
    }
}
