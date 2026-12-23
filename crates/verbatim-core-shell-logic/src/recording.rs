//! Whether this Core records, in one value ([`Recording`]), and what each
//! request and answer about it comes to, live and replayed
//! (`books/dev/src/explanation/design/copying-the-ring.md`).
//! Nothing here is stepped.
//!
//! A start asks the guardian first, which makes the folder. Core then begins
//! its own copying before it tells any reader, so that no reader's log holds a
//! message Core's lacks. A stop saves every rest first, since a rest ends its log
//! and a reader told to stop copies no more, and closes Core's sound file, which
//! the recording process then joins to the video. Core's own copying that ends early
//! stops the recording the same way, with nobody to answer.
//!
//! What the user hears of it is each function's answer: a start and a stop when
//! they are done, a start that failed, an early end at once; nothing of a request
//! its state refuses.

use serde::{Deserialize, Serialize};
use verbatim_core_rewrite::ToChild;
use verbatim_model::Message;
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
        /// What Core's sound file lacks, once the rests are saved.
        sound: Option<ShortLog>,
        /// Who asked; none where Core's own copying ended early, which was
        /// said then.
        #[serde(skip)]
        reply: Option<R>,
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

    /// Why a request this state is not for is refused.
    fn refuses(&self) -> Answered {
        let why = match self {
            Self::Off => NOT_RECORDING,
            Self::Starting { .. } => RECORDING_STARTS,
            Self::On { .. } => RECORDING_ALREADY,
            Self::Stopping { .. } => RECORDING_STOPS,
        };
        Answered::Refused(why.to_owned())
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

/// What a stop is answered where none runs.
pub const NOT_RECORDING: &str = "Verbatim is not recording";
/// What either request is answered while a recording starts, which it does not
/// change.
pub const RECORDING_STARTS: &str = "Verbatim is already starting a recording, which goes on; it can be stopped once it has started";
/// What a start is answered while one runs.
pub const RECORDING_ALREADY: &str = "Verbatim is recording already";
/// What either request is answered while a recording stops.
pub const RECORDING_STOPS: &str = "Verbatim is already stopping a recording";

type Reply<O> = <<O as Outside>::Parts as Parts>::Reply;

/// A client asks for a recording into `folder`, with a `video` or without.
pub(crate) fn start<O: Outside>(outside: &mut O, folder: String, video: bool, reply: Reply<O>) {
    let recording = outside.recording();
    if !matches!(recording, Recording::Off) {
        let refused = recording.refuses();
        outside.recording_told(Some(reply), refused);
        return;
    }
    *recording = Recording::Starting {
        folder: Utf16::from(folder.as_str()),
        reply,
    };
    outside.ask_guardian(ToGuardian::StartRecording {
        level: if video {
            RecordingLevel::Video
        } else {
            RecordingLevel::Detailed
        },
        folder,
    });
}

/// A client asks for the recording's end.
pub(crate) fn stop<O: Outside>(outside: &mut O, reply: Reply<O>) {
    match std::mem::take(outside.recording()) {
        Recording::On { folder, copying } => stopping(outside, folder, copying, Some(reply)),
        other @ (Recording::Off | Recording::Starting { .. } | Recording::Stopping { .. }) => {
            let refused = other.refuses();
            *outside.recording() = other;
            outside.recording_told(Some(reply), refused);
        }
    }
}

/// Core's own copying ended before Core: the recording stops, unless it has
/// been asked to.
pub(crate) fn copying_ended<O: Outside>(outside: &mut O) -> Option<Message> {
    match std::mem::take(outside.recording()) {
        Recording::On { folder, copying } => {
            stopping(outside, folder, copying, None);
            Some(Message::RecordingStopped)
        }
        other @ (Recording::Off | Recording::Starting { .. } | Recording::Stopping { .. }) => {
            *outside.recording() = other;
            None
        }
    }
}

/// The recording into `folder` begins to stop, as `reply` asked, if any did.
fn stopping<O: Outside>(
    outside: &mut O,
    folder: Utf16,
    copying: O::Copying,
    reply: Option<Reply<O>>,
) {
    outside.save_rests(&folder, copying);
    *outside.recording() = Recording::Stopping {
        folder,
        sound: None,
        reply,
    };
}

/// The guardian answered.
pub(crate) fn guardian_answered<O: Outside>(
    outside: &mut O,
    answer: FromGuardian,
    by: &impl Sends,
) -> Option<Message> {
    match (std::mem::take(outside.recording()), answer) {
        (
            Recording::Starting { folder, reply },
            FromGuardian::RecordingStarted(Started::Ready(video)),
        ) => {
            let (copying, _) = outside.begin_copying(&folder, by);
            *outside.recording() = Recording::On {
                folder: folder.clone(),
                copying,
            };
            // Only where the video runs, by whose start the sound is placed.
            if video == VideoOf::Running {
                outside.record_sound(&folder);
            }
            tell_readers(outside, &ToReader::StartRecording(folder.clone()), by);
            outside.recording_told(Some(reply), Answered::Started(folder, video));
            Some(match video {
                VideoOf::NotAsked => Message::RecordingEnabled,
                VideoOf::Running => Message::RecordingVideoEnabled,
                VideoOf::Failed => Message::RecordingVideoFailed,
            })
        }
        (
            Recording::Starting { reply, .. },
            FromGuardian::RecordingStarted(Started::Refused(why)),
        ) => {
            outside.recording_told(Some(reply), Answered::Refused(why));
            Some(Message::RecordingFailed)
        }
        (
            Recording::Stopping { reply, .. },
            FromGuardian::RecordingStopped(Stopped::Unsealed(why)),
        ) => {
            outside.recording_told(reply, Answered::Refused(why));
            None
        }
        (
            Recording::Stopping {
                folder,
                sound,
                reply,
            },
            FromGuardian::RecordingStopped(Stopped::Sealed(mut short)),
        ) => {
            short.extend(sound);
            outside.recording_told(reply, Answered::Stopped(folder, short));
            None
        }
        (recording, answer) => {
            *outside.recording() = recording;
            outside.defect(Defect::UnaskedAnswer(answer));
            None
        }
    }
}

/// Every rest a stop saves is written or has failed, and Core's sound file is
/// closed, lacking `lacks`: each reader and the guardian are told.
pub(crate) fn rests_saved<O: Outside>(
    outside: &mut O,
    lacks: Option<ShortLog>,
    by: &impl Sends,
) -> Option<Message> {
    let Recording::Stopping { reply, sound, .. } = outside.recording() else {
        outside.defect(Defect::UnaskedRests);
        return None;
    };
    *sound = lacks;
    let said = reply.is_some().then_some(Message::RecordingStopped);
    tell_readers(outside, &ToReader::StopRecording, by);
    outside.ask_guardian(ToGuardian::StopRecording);
    said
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
