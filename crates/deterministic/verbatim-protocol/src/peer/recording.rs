//! The messages about a recording started and stopped while Verbatim runs:
//! Core's two requests of its guardian, on their private pipe, the guardian's
//! one answer to each, and what Core tells each reader
//! (`books/dev/src/explanation/design/copying-the-ring.md`, "The messages").

use std::ffi::OsStr;

use serde::{Deserialize, Serialize};
use verbatim_windows_calls::utf16::Utf16;

/// How much a recording holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecordingLevel {
    /// `detailed`: the logs.
    Detailed,
    /// `video`: the logs, with a video of the screen and Verbatim's audio.
    Video,
}

impl RecordingLevel {
    /// The flag of Core's command line that its name follows.
    pub const FLAG: &str = "--recording";

    /// Its name on a command line.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Detailed => "detailed",
            Self::Video => "video",
        }
    }

    /// The level `name` names.
    #[must_use]
    pub fn parse(name: &OsStr) -> Option<Self> {
        match name.to_str()? {
            "detailed" => Some(Self::Detailed),
            "video" => Some(Self::Video),
            _ => None,
        }
    }
}

/// A request of Core's.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToGuardian {
    /// Makes the recording's folder, starts copying the guardian's own log to it
    /// and runs the recording process.
    StartRecording {
        /// The recording's level.
        level: RecordingLevel,
        /// Its folder, absolute, absent or empty.
        folder: String,
    },
    /// Ends the recording, every other log's rest being saved, and seals it.
    StopRecording,
}

/// What Core tells a reader, on the reader's own pipe, whichever kind it is. A
/// reader launched during a recording has its folder on its command line
/// instead. Neither is answered: at a stop Core saves the reader's log itself.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ToReader {
    /// Record into this folder.
    StartRecording(Utf16),
    /// Record no more.
    StopRecording,
}

/// The guardian's answer to a request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum FromGuardian {
    /// To `StartRecording`.
    RecordingStarted(Started),
    /// To `StopRecording`.
    RecordingStopped(Stopped),
}

/// What came of a start.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Started {
    /// The recording runs.
    Ready(VideoOf),
    /// None was started, with why.
    Refused(String),
}

/// What came of a recording's video as it started.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum VideoOf {
    /// Its level has none.
    NotAsked,
    /// It runs.
    Running,
    /// It did not start, and the recording runs without it.
    Failed,
}

/// What came of a stop.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Stopped {
    /// The recording is sealed. Each log that ends early, was not recorded or
    /// cannot be replayed is listed, then what its video lacks.
    Sealed(Vec<Named>),
    /// It is not, or none ran, with why.
    Unsealed(String),
}

/// What the answer to a stop names of a sealed recording.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Named {
    /// It lacks a part of what was recorded: the user is told so.
    Lacking(ShortLog),
    /// A log that lacks nothing its process wrote, and has nowhere to start a replay.
    Whole(ShortLog),
}

impl Named {
    /// What is named.
    #[must_use]
    pub fn log(self) -> ShortLog {
        match self {
            Self::Lacking(log) | Self::Whole(log) => log,
        }
    }
}

/// A log of a recording that is not whole, or its video or a sound file of that.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShortLog {
    /// The log's name, or the file's.
    pub log: String,
    /// Why.
    pub why: String,
}

impl From<Started> for FromGuardian {
    fn from(started: Started) -> Self {
        Self::RecordingStarted(started)
    }
}

impl From<Stopped> for FromGuardian {
    fn from(stopped: Stopped) -> Self {
        Self::RecordingStopped(stopped)
    }
}
