//! Whether this Core records, in one value ([`Recording`]), and what each
//! request and answer about it comes to, live and replayed
//! (`books/dev/src/explanation/design/copying-the-ring.md`).
//! Core's shell holds the value, on Core's thread, and only the functions here
//! move it from one state to another. Nothing here is stepped.
//!
//! A start asks the guardian first, which makes the folder. Core then begins
//! its own copying before it tells any reader, so that no reader's log holds a
//! message Core's lacks. A stop saves every rest first, since a rest ends its log
//! and a reader told to stop copies no more, and closes Core's sound file, which
//! the recording process then joins to the video. Core's own copying that ends early
//! stops the recording the same way, with nobody to answer.
//!
//! What the user hears of it is each function's answer: a start once it is done or
//! failed, an early end at once, a stop that was asked for as it is being saved, and
//! what came of either; nothing of a request its state refuses.
//!
//! The user's exit stops a recording that was asked for, and Core quits once what came
//! of it was said ([`exit`]). Meanwhile Core goes on as before, and a second exit quits
//! at once. Its two waits, for the recording and then for those words, each end by
//! [`QUIT_WAITS`], one of the reducer's timers.

use std::time::Duration;

use serde::{Deserialize, Serialize};
use verbatim_core::{Input, Leaving, Speech, ToChild};
use verbatim_model::{Message, SegmentContent, UtteranceId};
use verbatim_protocol::peer::PeerGeneration;
use verbatim_protocol::peer::recording::{
    FromGuardian, Named, RecordingLevel, ShortLog, Started, Stopped, ToGuardian, ToReader, VideoOf,
};
use verbatim_protocol::speech::{SpeechAnswer, SpeechProgress};
use verbatim_windows_calls::api::{Hands, Sends};
use verbatim_windows_calls::utf16::Utf16;

use crate::effects;
#[cfg(doc)]
use crate::inbox::Item;
use crate::inbox::Parts;
use crate::items;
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
        /// How it began.
        began: Began,
        /// Core's copying.
        #[serde(skip)]
        copying: C,
    },
    /// It is being saved.
    Stopping {
        /// Its folder.
        folder: Utf16,
        /// How far that is.
        stage: Stage,
        /// What follows it.
        then: Then<R>,
    },
    /// What came of the recording a quit waited for is being said, and Core quits once
    /// it has been. Where the quit stopped waiting, the rests may still be being saved or
    /// the guardian sealing. This does not say which, so rests told of twice here would
    /// ask the guardian twice: Core's shell tells of them once.
    Quitting(LastWords),
}

/// How far a recording's stop is.
#[derive(Debug, Serialize, Deserialize)]
pub enum Stage {
    /// The rests are being saved, and Core's sound file closed.
    Saving,
    /// The guardian was asked to seal the folder.
    Sealing {
        /// What Core's sound file lacks, if anything.
        sound: Option<ShortLog>,
    },
}

/// How a recording that runs began, which says what the user's exit does with it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Began {
    /// Core was launched to make it, so it holds Core's quit.
    Launched,
    /// A client of this Core's asked for it, so the exit saves it first.
    Asked,
}

/// What follows a recording's stop.
#[derive(Debug, Serialize, Deserialize)]
#[serde(bound(serialize = "", deserialize = "R: Default"))]
pub enum Then<R> {
    /// Nothing: Core's own copying ended early, which was said then.
    Nothing,
    /// The answer to the client that asked for it.
    Answer(#[serde(skip)] R),
    /// Core's quit, after the answer to a client that had asked for the stop before.
    Quit(#[serde(skip)] Option<R>),
}

impl<R> Then<R> {
    /// Who is answered.
    fn reply(self) -> Option<R> {
        match self {
            Self::Nothing => None,
            Self::Answer(reply) => Some(reply),
            Self::Quit(reply) => reply,
        }
    }
}

/// How far the last words of a quit are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum LastWords {
    /// They wait their turn in Core's queue.
    Queued(Message),
    /// This utterance says them.
    Said(UtteranceId),
}

impl<C, R> Recording<C, R> {
    /// A Core's that its guardian launched to record into `folder`, or not to.
    #[must_use]
    pub fn launched(folder: Option<Utf16>, copying: C) -> Self {
        folder.map_or(Self::Off, |folder| Self::On {
            folder,
            began: Began::Launched,
            copying,
        })
    }

    /// The folder a process of this Core's records into now: none while a
    /// recording starts or stops.
    #[must_use]
    pub const fn folder(&self) -> Option<&Utf16> {
        match self {
            Self::On { folder, .. } => Some(folder),
            Self::Off | Self::Starting { .. } | Self::Stopping { .. } | Self::Quitting(_) => None,
        }
    }

    /// Why a request this state is not for is refused.
    fn refuses(&self) -> Answered {
        let why = match self {
            Self::Off => NOT_RECORDING,
            Self::Starting { .. } => RECORDING_STARTS,
            Self::On { .. } => RECORDING_ALREADY,
            Self::Stopping { .. } | Self::Quitting(_) => RECORDING_STOPS,
        };
        Answered::Refused(why.to_owned())
    }
}

/// What the recording is told in Core's inbox, each an [`Item`] whose line is its
/// own.
#[derive(Debug, Serialize, Deserialize)]
pub enum ToRecording {
    /// The guardian answered a request of Core's about a recording, or cannot.
    Guardian(FromGuardian),
    /// Each rest a recording's stop saves is written or has failed, and Core's
    /// sound file is closed: what that lacks, if anything.
    RestsSaved(Option<ShortLog>),
    /// Core's copying began in this run: posted by Core's thread to itself
    /// behind all that waits, and taking it makes the first checkpoint due.
    RecordingBegun,
    /// Core's own copying ended before Core: posted by Core's thread to itself,
    /// once, so that the recording stops with nobody asking.
    CopyingEnded,
}

/// What the recording has [`Outside::record`] do. `C` and `R` are as
/// [`Recording`]'s. To begin Core's own copying is none of these, since its body
/// needs the copying back ([`Outside::begin_copying`]).
#[derive(Debug)]
pub enum RecordingAct<C, R> {
    /// Ask the guardian, whose answer comes as [`ToRecording::Guardian`],
    /// whatever fails.
    AskGuardian(ToGuardian),
    /// Record what Core plays from now on to its sound file in this folder, for
    /// the recording's video.
    RecordSound(Utf16),
    /// Save, away from Core's thread, the rest of Core's log and of each
    /// reader's, ending each, and close Core's sound file, if it writes one;
    /// [`ToRecording::RestsSaved`] comes then, whatever fails.
    SaveRests {
        /// The recording's folder.
        folder: Utf16,
        /// Core's own copying, which ends there and then.
        copying: C,
    },
    /// Answer a request about a recording.
    Told {
        /// Who asked; none for one that no client stopped, which ended early or at
        /// a quit, and is only logged.
        reply: Option<R>,
        /// The answer.
        answer: Answered,
    },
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
/// What a client's stop is answered where a quit waits for it no longer.
pub const STILL_SAVING: &str = "Verbatim quits while the recording is still being saved; its folder holds recording.sqlite once it is";

/// How long the user's exit waits for the recording to be saved, and then again for the
/// words that say what came of it, so that no speech holds the quit.
pub const QUIT_WAITS: Duration = Duration::from_secs(10);

type Reply<O> = <<O as Outside>::Parts as Parts>::Reply;

/// What the recording is `told` comes to.
pub(crate) fn take<O: Outside>(outside: &mut O, told: ToRecording, by: &impl Sends) -> Vec<Input> {
    match told {
        ToRecording::Guardian(answer) => guardian_answered(outside, answer, by),
        ToRecording::RestsSaved(lacks) => said(rests_saved(outside, lacks, by)),
        ToRecording::CopyingEnded => said(copying_ended(outside)),
        // Its taking is what makes Core's first checkpoint due.
        ToRecording::RecordingBegun => Vec::new(),
    }
}

/// The input that has `message` said, if there is one.
fn said(message: Option<Message>) -> Vec<Input> {
    message.map(Input::Say).into_iter().collect()
}

/// A client asks for a recording into `folder`, with a `video` or without.
pub(crate) fn start<O: Outside>(outside: &mut O, folder: String, video: bool, reply: Reply<O>) {
    let recording = outside.recording();
    if !matches!(recording, Recording::Off) {
        let refused = recording.refuses();
        outside.record(RecordingAct::Told {
            reply: Some(reply),
            answer: refused,
        });
        return;
    }
    *recording = Recording::Starting {
        folder: Utf16::from(folder.as_str()),
        reply,
    };
    outside.record(RecordingAct::AskGuardian(ToGuardian::StartRecording {
        level: if video {
            RecordingLevel::Video
        } else {
            RecordingLevel::Detailed
        },
        folder,
    }));
}

/// A client asks for the recording's end.
pub(crate) fn stop<O: Outside>(outside: &mut O, reply: Reply<O>) {
    if let Some((folder, copying)) = running(outside) {
        return stopping(outside, folder, copying, Then::Answer(reply));
    }
    let refused = outside.recording().refuses();
    outside.record(RecordingAct::Told {
        reply: Some(reply),
        answer: refused,
    });
}

/// The recording that runs, taken to be stopped; none, and nothing taken, where none
/// does.
fn running<O: Outside>(outside: &mut O) -> Option<(Utf16, O::Copying)> {
    let recording = outside.recording();
    recording.folder()?;
    if let Recording::On {
        folder, copying, ..
    } = std::mem::take(recording)
    {
        return Some((folder, copying));
    }
    None
}

/// Core's own copying ended before Core: the recording stops, unless it has
/// been asked to.
fn copying_ended<O: Outside>(outside: &mut O) -> Option<Message> {
    let (folder, copying) = running(outside)?;
    stopping(outside, folder, copying, Then::Nothing);
    Some(Message::RecordingStopped)
}

/// The user's exit: what the reducer is given where a recording is saved first, one that
/// was asked for or one that stops already. None where Core quits now: at a second exit,
/// or with nothing to save, as a recording Core was launched to make holds its quit.
pub(crate) fn exit<O: Outside>(outside: &mut O) -> Option<Vec<Input>> {
    match outside.recording() {
        Recording::On {
            began: Began::Asked,
            ..
        } => {
            let (folder, copying) = running(outside)?;
            stopping(outside, folder, copying, Then::Quit(None));
        }
        Recording::Stopping {
            then: then @ (Then::Nothing | Then::Answer(_)),
            ..
        } => {
            let reply = std::mem::replace(then, Then::Nothing).reply();
            *then = Then::Quit(reply);
        }
        Recording::Off
        | Recording::Starting { .. }
        | Recording::On { .. }
        | Recording::Stopping { .. }
        | Recording::Quitting(_) => return None,
    }
    Some(vec![Input::Remind(QUIT_WAITS)])
}

/// Has `message` said, after which Core quits. Its time is asked for first, since the
/// step that has it said fires a timer due by then, which the wait before may have left.
fn last_said(outside: &mut impl Outside, message: Message) -> Vec<Input> {
    *outside.recording() = Recording::Quitting(LastWords::Queued(message));
    vec![Input::Remind(QUIT_WAITS), Input::Say(message)]
}

/// Core says `speech` as `utterance`, which may be the last words of a quit.
pub(crate) fn saying(outside: &mut impl Outside, utterance: UtteranceId, speech: &Speech) {
    if let Recording::Quitting(last) = outside.recording()
        && let LastWords::Queued(message) = *last
        && (speech.segments().iter())
            .any(|segment| segment.content == SegmentContent::Message(message).into())
    {
        *last = LastWords::Said(utterance);
    }
}

/// Whether `answer` is the end of the last words of a quit: spoken, or cut by a key as
/// any others may be.
pub(crate) fn spoken(outside: &mut impl Outside, answer: &SpeechAnswer) -> bool {
    matches!(
        (outside.recording(), answer),
        (
            Recording::Quitting(LastWords::Said(last)),
            SpeechAnswer::Spoke(SpeechProgress::Ended { utterance }),
        ) if *last == utterance.id()
    )
}

/// The time a quit gave itself is over: for the recording, which its recording process
/// goes on saving, or for its last words.
pub(crate) fn reminded(outside: &mut impl Outside, by: &impl Hands) -> Vec<Input> {
    match outside.recording() {
        Recording::Stopping {
            then: Then::Quit(reply),
            ..
        } => {
            let reply = reply.take();
            outside.record(RecordingAct::Told {
                reply,
                answer: Answered::Refused(STILL_SAVING.to_owned()),
            });
            last_said(outside, Message::RecordingStillSaving)
        }
        Recording::Quitting(_) => items::quit(outside, Leaving::Quit, by),
        // Only a quit asks to be reminded, and none is taken back.
        Recording::Off
        | Recording::Starting { .. }
        | Recording::On { .. }
        | Recording::Stopping { .. } => Vec::new(),
    }
}

/// The recording into `folder` begins to stop, which `then` follows.
fn stopping<O: Outside>(outside: &mut O, folder: Utf16, copying: O::Copying, then: Then<Reply<O>>) {
    outside.record(RecordingAct::SaveRests {
        folder: folder.clone(),
        copying,
    });
    *outside.recording() = Recording::Stopping {
        folder,
        stage: Stage::Saving,
        then,
    };
}

/// The guardian answered.
fn guardian_answered<O: Outside>(
    outside: &mut O,
    answer: FromGuardian,
    by: &impl Sends,
) -> Vec<Input> {
    let said = match (std::mem::take(outside.recording()), answer) {
        (
            Recording::Starting { folder, reply },
            FromGuardian::RecordingStarted(Started::Ready(video)),
        ) => {
            let (copying, _) = outside.begin_copying(&folder, by);
            *outside.recording() = Recording::On {
                folder: folder.clone(),
                began: Began::Asked,
                copying,
            };
            // Only where the video runs, by whose start the sound is placed.
            if video == VideoOf::Running {
                outside.record(RecordingAct::RecordSound(folder.clone()));
            }
            tell_readers(outside, &ToReader::StartRecording(folder.clone()), by);
            outside.record(RecordingAct::Told {
                reply: Some(reply),
                answer: Answered::Started(folder, video),
            });
            match video {
                VideoOf::NotAsked => Message::RecordingEnabled,
                VideoOf::Running => Message::RecordingVideoEnabled,
                VideoOf::Failed => Message::RecordingVideoFailed,
            }
        }
        (
            Recording::Starting { reply, .. },
            FromGuardian::RecordingStarted(Started::Refused(why)),
        ) => {
            outside.record(RecordingAct::Told {
                reply: Some(reply),
                answer: Answered::Refused(why),
            });
            Message::RecordingFailed
        }
        (
            Recording::Stopping {
                folder,
                stage: Stage::Sealing { sound },
                then,
            },
            FromGuardian::RecordingStopped(stopped),
        ) => {
            let (answer, came) = match stopped {
                Stopped::Unsealed(why) => (Answered::Refused(why), Message::RecordingNotSaved),
                Stopped::Sealed(named) => {
                    let lacks = |named: &Named| matches!(named, Named::Lacking(_));
                    let came = if sound.is_some() || named.iter().any(lacks) {
                        Message::RecordingPartlySaved
                    } else {
                        Message::RecordingSaved
                    };
                    let short = named.into_iter().map(Named::log).chain(sound);
                    (Answered::Stopped(folder, short.collect()), came)
                }
            };
            let quits = matches!(then, Then::Quit(_));
            outside.record(RecordingAct::Told {
                reply: then.reply(),
                answer,
            });
            if quits {
                return last_said(outside, came);
            }
            came
        }
        // It waited no longer, and said so.
        (quitting @ Recording::Quitting(_), FromGuardian::RecordingStopped(_)) => {
            *outside.recording() = quitting;
            return Vec::new();
        }
        (recording, answer) => {
            *outside.recording() = recording;
            outside.defect(Defect::UnaskedAnswer(answer));
            return Vec::new();
        }
    };
    vec![Input::Say(said)]
}

/// Every rest a stop saves is written or has failed, and Core's sound file is
/// closed, lacking `lacks`: each reader and the guardian are told.
fn rests_saved<O: Outside>(
    outside: &mut O,
    lacks: Option<ShortLog>,
    by: &impl Sends,
) -> Option<Message> {
    let said = match outside.recording() {
        Recording::Stopping {
            then,
            stage: stage @ Stage::Saving,
            ..
        } => {
            *stage = Stage::Sealing { sound: lacks };
            !matches!(then, Then::Nothing)
        }
        // A quit waited for them no longer: the recording is still to be sealed.
        Recording::Quitting(_) => false,
        Recording::Off
        | Recording::Starting { .. }
        | Recording::On { .. }
        | Recording::Stopping { .. } => {
            outside.defect(Defect::UnaskedRests);
            return None;
        }
    };
    tell_readers(outside, &ToReader::StopRecording, by);
    outside.record(RecordingAct::AskGuardian(ToGuardian::StopRecording));
    said.then_some(Message::RecordingSaving)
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
