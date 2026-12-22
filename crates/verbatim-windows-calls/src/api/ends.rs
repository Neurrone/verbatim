//! How a thread's spans begin and end where no item or message says so
//! (`docs/design/complete-recordings.md`, "Spans"): what ends a root with
//! no input, why a loop is over, and why nothing was read.

use std::io;

use serde::{Deserialize, Serialize};

use super::carrier::{AfterTurns, Carrier, Start};
use super::{Only, Writes};

/// What ends a root with neither a message nor an item, an input of its
/// thread's as each of those is.
#[derive(Clone, Copy, Debug)]
pub enum Halt<'a> {
    /// The pipe it reads ended between two frames.
    PipeEnded,
    /// The pipe it reads failed, or ended inside a frame.
    PipeFailed(&'a io::Error),
    /// What followed the pipe's last frame is no frame, for this reason.
    Unframed(&'a str),
    /// Its thread's wait failed.
    Wait(&'a io::Error),
}

/// Why a thread's loop is over: the last fact of its turns.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Over {
    /// It was told to end, or what it takes from was closed: a worker's, the
    /// registration thread's and the event thread's.
    Ended,
    /// A reader's root's, whose other threads then end in turn, with the exit
    /// code its process ends with.
    Reader {
        /// The code.
        code: u32,
        /// Why, as the shell's own reason writes itself.
        why: String,
    },
    /// A reader's root's, at a defect of its shell's: its process ends at once,
    /// with this code, holding everything, so no other thread of its ends.
    AtOnce {
        /// The code.
        code: u32,
        /// Why, as the shell's own reason writes itself.
        why: String,
    },
    /// Core's, by the exit its last turn asked. What Core's thread still
    /// takes and does follows it, up to its log's `stopped` line.
    Exit(Leaves),
    /// Core's, by a failed wait, a lost thread or a panic, as this says. What
    /// its end sends follows it.
    Stopped(String),
}

impl Over {
    /// Whether it is Core's, whose thread goes on after its loop: no other
    /// thread takes, calls or hands on anything after its own.
    #[must_use]
    pub const fn goes_on(&self) -> bool {
        match self {
            Self::Exit(_) | Self::Stopped(_) => true,
            Self::Ended | Self::Reader { .. } | Self::AtOnce { .. } => false,
        }
    }
}

/// How Core leaves.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Leaves {
    /// Verbatim quits.
    Quit,
    /// A new Verbatim replaces this one.
    Replaced,
}

/// Why something was not done, as its `refused` line says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Refusal {
    /// A counted call, by the gate: its worker was abandoned.
    Abandoned,
    /// An event: it came while its thread's reads were in use, inside one of
    /// them or inside the call that set its hook.
    InUse,
    /// An event: its thread could not join the apartment.
    NoApartment,
}

/// What a sink made of a callback: read, or dropped with nothing read. A sink
/// that drops none gives `()`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Heard {
    /// It was read, whatever was kept of it.
    Read,
    /// It was dropped, for this reason.
    Dropped(Refusal),
}

impl From<()> for Heard {
    fn from((): ()) -> Self {
        Self::Read
    }
}

impl<R: Writes> Carrier<Start, R> {
    /// Ends the loop of a thread whose turns are not held here: one that
    /// could not begin them, one whose turns a panic took, or the registration
    /// thread, whose turns are made for each item. Nothing is taken after it.
    #[must_use = "what the thread writes after its loop is written by it"]
    pub fn over(self, why: &Over) -> AfterTurns {
        AfterTurns::of(self.through(), why)
    }

    /// Ends the loop as what this gives is dropped, unless it unwinds: the
    /// event thread's, whose loop runs in Windows' calls.
    #[must_use = "dropped at once, it ends the loop at once"]
    pub fn until_dropped(self) -> UntilDropped {
        UntilDropped {
            recorder: self.through(),
        }
    }
}

/// A loop's end, told as this is dropped ([`Carrier::until_dropped`]).
pub struct UntilDropped {
    recorder: &'static dyn Writes,
}

impl std::fmt::Debug for UntilDropped {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("UntilDropped")
            .finish_non_exhaustive()
    }
}

impl Drop for UntilDropped {
    fn drop(&mut self) {
        self.recorder.over(&Over::Ended, Only(()));
    }
}
