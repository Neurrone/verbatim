//! The lines that begin and end a thread's spans where no item, message or
//! callback says so (`books/dev/src/explanation/design/replay.md`, "Spans").

use std::num::{NonZeroU32, NonZeroU64};

use serde::{Deserialize, Serialize};
pub use verbatim_windows_calls::api::{CoreStop, Over, Refusal};

use super::IoFailure;

/// What ends a root with neither a message nor an item, taken by its thread
/// as an input: a reader's root's, or, for a failed wait, Core's too.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Halt {
    /// Core's pipe ended between two frames.
    PipeEnded,
    /// Core's pipe failed, or ended inside a frame.
    PipeFailed(IoFailure),
    /// What followed the pipe's last frame is no frame, for this reason.
    Unframed(String),
    /// The frame at this place on Core's pipe is not JSON, so no root takes
    /// it: its body, as it was read. Any other frame has a `receive` line.
    NotJson {
        /// Its place on the pipe.
        place: NonZeroU32,
        /// Its body.
        body: Vec<u8>,
    },
    /// The thread's wait failed.
    Wait(IoFailure),
}

/// The thread's own timer, stepped before the input its last opener names,
/// whose due had come by then.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Due {
    /// When it was due, in microseconds on the run's clock.
    pub at: u64,
}

/// A callback inside no call, on a thread that Windows owns, returned.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ended {
    /// The number of its `delivered` line.
    pub delivered: NonZeroU64,
}
