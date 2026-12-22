//! Whether this Core records, in one value ([`Recording`]), and what each
//! request and answer about it comes to, live and replayed
//! (`docs/design/recording-by-copying-the-ring.md`, sections 5, 6 and 8).
//! Nothing here is stepped.
//!
//! A start asks the guardian first, which makes the folder. Core then begins
//! its own copying before it tells any reader, so that no reader's log holds a
//! message Core's lacks. A stop saves every rest first, since a rest ends its log
//! and a reader told to stop copies no more.

use serde::{Deserialize, Serialize};
use verbatim_core_rewrite::ToChild;
use verbatim_protocol::peer::PeerGeneration;
use verbatim_protocol::peer::recording::{
    FromGuardian, RecordingLevel, ShortLog, Started, Stopped, ToGuardian, ToReader, VideoOf,
};
use verbatim_windows_calls::api::Sends;
use verbatim_windows_calls::utf16::Utf16;

use crate::effects;
use crate::inbox::Parts;
use crate::outside::{Defect, Outside};

/// Whether this Core records: `C` is its own copying, and `R` a request's
/// reply token. Neither is written in a root part.
#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(bound(serialize = "", deserialize = "C: Default, R: Default"))]
pub enum Recording<C, R> {
    /// It does not.
    #[default]
    Off,
    /// The guardian was asked to start one.
    Starting {
        /// Its folder.
        folder: Utf16,
        /// Who asked.
        #[serde(skip)]
        reply: R,
    },
    /// It records, and so does every reader.
    On {
        /// Its folder.
        folder: Utf16,
        /// Core's copying.
        #[serde(skip)]
        copying: C,
    },
    /// The rests are being saved, then the guardian seals.
    Stopping {
        /// Its folder.
        folder: Utf16,
        /// Core's copying, until the rests are saved.
        #[serde(skip)]
        copying: C,
        /// Who asked.
        #[serde(skip)]
        reply: R,
    },
}

impl<C, R> Recording<C, R> {
    /// A Core's that its guardian launched to record into `folder`, or not to.
    #[must_use]
    pub fn launched(folder: Option<Utf16>, copying: C) -> Self {
        folder.map_or(Self::Off, |folder| Self::On { folder, copying })
    }

    /// The folder a process of this Core's records into now: none while a
    /// recording starts or stops.
    #[must_use]
    pub const fn folder(&self) -> Option<&Utf16> {
        match self {
            Self::On { folder, .. } => Some(folder),
            Self::Off | Self::Starting { .. } | Self::Stopping { .. } => None,
        }
    }

    /// This, as a root part holds it.
    #[must_use]
    pub fn saved(&self) -> Recording<(), ()> {
        match self {
            Self::Off => Recording::Off,
            Self::Starting { folder, .. } => Recording::Starting {
                folder: folder.clone(),
                reply: (),
            },
            Self::On { folder, .. } => Recording::On {
                folder: folder.clone(),
                copying: (),
            },
            Self::Stopping { folder, .. } => Recording::Stopping {
                folder: folder.clone(),
                copying: (),
                reply: (),
            },
        }
    }
}

/// What a client is answered.
#[derive(Debug, PartialEq, Eq)]
pub enum Answered {
    /// Core records into this folder, and every running reader has been told.
    Started(Utf16, VideoOf),
    /// The recording in this folder is sealed, these logs of it not whole.
    Stopped(Utf16, Vec<ShortLog>),
    /// Why there is none.
    Refused(String),
}

/// What a start is answered in any state but off.
pub const RECORDING_ALREADY: &str = "Verbatim is recording already";
/// What a stop is answered in any state but on.
pub const NOT_RECORDING: &str = "Verbatim is not recording";

type Reply<O> = <<O as Outside>::Parts as Parts>::Reply;

/// A client asks for a recording into `folder`.
pub(crate) fn start<O: Outside>(outside: &mut O, folder: String, reply: Reply<O>) {
    let recording = outside.recording();
    if !matches!(recording, Recording::Off) {
        return outside.recording_told(reply, Answered::Refused(RECORDING_ALREADY.to_owned()));
    }
    *recording = Recording::Starting {
        folder: Utf16::from(folder.as_str()),
        reply,
    };
    outside.ask_guardian(ToGuardian::StartRecording {
        level: RecordingLevel::Detailed,
        folder,
    });
}

/// A client asks for the recording's end.
pub(crate) fn stop<O: Outside>(outside: &mut O, reply: Reply<O>) {
    match std::mem::take(outside.recording()) {
        Recording::On { folder, copying } => {
            outside.save_rests(&folder);
            *outside.recording() = Recording::Stopping {
                folder,
                copying,
                reply,
            };
        }
        other @ (Recording::Off | Recording::Starting { .. } | Recording::Stopping { .. }) => {
            *outside.recording() = other;
            outside.recording_told(reply, Answered::Refused(NOT_RECORDING.to_owned()));
        }
    }
}

/// The guardian answered.
pub(crate) fn guardian_answered<O: Outside>(
    outside: &mut O,
    answer: FromGuardian,
    by: &impl Sends,
) {
    match (std::mem::take(outside.recording()), answer) {
        (
            Recording::Starting { folder, reply },
            FromGuardian::RecordingStarted(Started::Ready(video)),
        ) => {
            let copying = outside.begin_copying(&folder, by);
            *outside.recording() = Recording::On {
                folder: folder.clone(),
                copying,
            };
            tell_readers(outside, &ToReader::StartRecording(folder.clone()), by);
            outside.recording_told(reply, Answered::Started(folder, video));
        }
        (
            Recording::Starting { reply, .. },
            FromGuardian::RecordingStarted(Started::Refused(why)),
        )
        | (
            Recording::Stopping { reply, .. },
            FromGuardian::RecordingStopped(Stopped::Unsealed(why)),
        ) => outside.recording_told(reply, Answered::Refused(why)),
        (
            Recording::Stopping { folder, reply, .. },
            FromGuardian::RecordingStopped(Stopped::Sealed(short)),
        ) => outside.recording_told(reply, Answered::Stopped(folder, short)),
        (recording, answer) => {
            *outside.recording() = recording;
            outside.defect(Defect::UnaskedAnswer(answer));
        }
    }
}

/// Every rest a stop saves is written or has failed: Core's copying ends, and
/// each reader and the guardian are told.
pub(crate) fn rests_saved<O: Outside>(outside: &mut O, by: &impl Sends) {
    let Recording::Stopping { copying, .. } = outside.recording() else {
        return outside.defect(Defect::UnaskedRests);
    };
    *copying = O::Copying::default();
    tell_readers(outside, &ToReader::StopRecording, by);
    outside.ask_guardian(ToGuardian::StopRecording);
}

/// The reader of `generation` started, launched to record into `launched`, or
/// not to: it is told what has changed since.
pub(crate) fn reader_started<O: Outside>(
    outside: &mut O,
    generation: PeerGeneration,
    launched: Option<&Utf16>,
    by: &impl Sends,
) {
    let now = outside.recording().folder();
    let message = match (launched, now) {
        (launched, Some(now)) if launched != Some(now) => ToReader::StartRecording(now.clone()),
        (Some(_), None) => ToReader::StopRecording,
        (None, None) | (_, Some(_)) => return,
    };
    effects::write(outside, generation, ToChild::Recording(message), by);
}

/// Tells each reader whose pipe is open, in the order of their generations.
fn tell_readers<O: Outside>(outside: &mut O, message: &ToReader, by: &impl Sends) {
    for generation in outside.open_readers() {
        effects::write(outside, generation, ToChild::Recording(message.clone()), by);
    }
}

#[cfg(test)]
mod tests;
