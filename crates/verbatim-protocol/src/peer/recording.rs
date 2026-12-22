//! The messages between the guardian and one Core, on their private pipe:
//! Core's two requests, to start and to stop a recording while Verbatim runs,
//! and the guardian's one answer to each
//! (`docs/design/recording-by-copying-the-ring.md`, "8. The messages").

use std::ffi::OsStr;

use serde::{Deserialize, Serialize};

/// How much a recording holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RecordingLevel {
    /// `detailed`: the logs.
    Detailed,
    /// `video`: the logs, with a video of the screen and Verbatim's audio.
    Video,
}

impl RecordingLevel {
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
    /// cannot be replayed is listed.
    Sealed(Vec<ShortLog>),
    /// It is not, or none ran, with why.
    Unsealed(String),
}

/// A log of a recording that is not whole.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShortLog {
    /// The log's name.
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
