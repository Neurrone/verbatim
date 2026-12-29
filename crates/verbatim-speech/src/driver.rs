//! The synth driver contract.
//!
//! Deliberately synchronous: a driver's [`speak`](SynthDriver::speak) blocks
//! the one thread of its synthesizer host (decision D18), pushing PCM into a
//! [`SynthSink`] and honoring cooperative cancellation through the sink's
//! return value. This shape maps one-to-one onto a Wasm component world later
//! (an exported `speak` calling host imports for PCM and index marks):
//! Verbatim owns all threading, a driver owns none.
//!
//! A driver only produces PCM and never plays it (decision D17): when an
//! utterance has been heard, and when playback reaches each index mark, is
//! measured by the audio mixer, for every driver alike.

use std::borrow::Cow;
use std::fmt;
use std::ops::ControlFlow;
use std::sync::Arc;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use verbatim_audio::{PcmFormat, Sound, SoundId};
use verbatim_model::{SpeechMark, TraceId, UtteranceId};

use verbatim_model::synth::{Setting, SettingId, SettingValue, SynthId};

/// A place in a speech sequence a driver reports as its audio reaches it:
/// one of the utterance's own marks, or the place of a sound.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum IndexMark {
    /// A mark of the utterance's, reported once it is heard.
    Speech(SpeechMark),
    /// Where the sound of this index in the sequence starts.
    Sound(u32),
}

impl IndexMark {
    /// The bit of a mark's number that says it is a sound's.
    const SOUND: u64 = 1 << 63;

    /// The number a synthesizer that takes marks by number or name is
    /// given, which [`from_number`](Self::from_number) reads back.
    #[must_use]
    pub fn number(self) -> u64 {
        match self {
            Self::Speech(SpeechMark(mark)) => u64::from(mark),
            Self::Sound(index) => Self::SOUND | u64::from(index),
        }
    }

    /// The mark of the number `number`, as a synthesizer reports it, or
    /// `None` for a number no mark has.
    #[must_use]
    pub fn from_number(number: u64) -> Option<Self> {
        if number & Self::SOUND == 0 {
            let mark = u32::try_from(number).ok()?;
            Some(Self::Speech(SpeechMark(mark)))
        } else {
            let index = u32::try_from(number & !Self::SOUND).ok()?;
            Some(Self::Sound(index))
        }
    }
}

/// One item of a [`SpeechSequence`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SpeechItem {
    /// Text to speak.
    Text(String),
    /// One letter or digit to speak as a character, in a synthesizer's spelling mode:
    /// one that has none, or none worth hearing, speaks it as text. It is one
    /// item, not NVDA's pair of commands, so that no mode can be left on.
    Character(char),
    /// Silence of this many milliseconds, which the synthesizer makes, as near
    /// to it as its own speed lets it. One before any words is heard, though
    /// the silence a synthesizer starts with is not
    /// ([`SpeechSequence::begins_with_break`]).
    Break {
        /// How long it is asked to be.
        milliseconds: u32,
    },
    /// A point to report when playback reaches it.
    Mark(IndexMark),
    /// Speak what follows with the pitch setting raised (or lowered) by
    /// this much from its configured value; `0` returns to it. A driver changes
    /// pitch within one synthesis, as NVDA's do.
    Pitch(i32),
    /// A sound that starts when playback reaches this place and plays on
    /// over the speech that follows, ended with the utterance (decision
    /// D17). A driver never sees one: the reducer gives it a mark of the
    /// place and has the mixer play the sound there. It is written as which it is, and read back as that
    /// sound with no samples.
    Sound(SoundCue),
}

impl SpeechItem {
    /// What it has a synthesizer say, none for what says nothing.
    #[must_use]
    pub fn words(&self) -> Option<Cow<'_, str>> {
        match self {
            Self::Text(text) => Some(Cow::Borrowed(text)),
            Self::Character(character) => Some(Cow::Owned(character.to_string())),
            Self::Break { .. } | Self::Mark(_) | Self::Pitch(_) | Self::Sound(_) => None,
        }
    }

    /// The point it has reported, if it is one.
    #[must_use]
    pub const fn mark(&self) -> Option<IndexMark> {
        match self {
            Self::Mark(mark) => Some(*mark),
            Self::Text(_)
            | Self::Character(_)
            | Self::Break { .. }
            | Self::Pitch(_)
            | Self::Sound(_) => None,
        }
    }

    /// The sound it plays, if it is one: what a piece of an utterance has only a mark
    /// of, by whose number the sound is found again.
    pub(crate) const fn sound(&self) -> Option<&SoundCue> {
        match self {
            Self::Sound(cue) => Some(cue),
            Self::Text(_)
            | Self::Character(_)
            | Self::Break { .. }
            | Self::Mark(_)
            | Self::Pitch(_) => None,
        }
    }

    /// The part of it from the byte `starts` to `ends`, or to its end, of a text; of
    /// any other, all.
    pub(crate) fn part(&self, starts: usize, ends: Option<usize>) -> Self {
        match self {
            Self::Text(text) => {
                let ends = ends.unwrap_or(text.len());
                Self::Text(text.get(starts..ends).unwrap_or_default().to_owned())
            }
            Self::Character(_)
            | Self::Break { .. }
            | Self::Mark(_)
            | Self::Pitch(_)
            | Self::Sound(_) => self.clone(),
        }
    }

    /// What `before` leaves in force for all that follows it, as the items that say so
    /// again: speech divided there says the rest with these first.
    #[must_use]
    pub fn in_force(before: &[Self]) -> Vec<Self> {
        let mut pitch = 0;
        for item in before {
            match item {
                Self::Pitch(offset) => pitch = *offset,
                Self::Text(_)
                | Self::Character(_)
                | Self::Break { .. }
                | Self::Mark(_)
                | Self::Sound(_) => {}
            }
        }
        let mut again = Vec::new();
        if pitch != 0 {
            again.push(Self::Pitch(pitch));
        }
        again
    }
}

/// A sound in a [`SpeechSequence`], or an event's: which indication it reports, the
/// decoded sound, and its gain.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SoundCue {
    /// The id of the indication the sound reports, such as
    /// `spelling-error`; the queued text names the sound by it.
    pub indication: String,
    /// The sound, written as which it is.
    #[serde(serialize_with = "sound_id", deserialize_with = "silent_sound")]
    pub sound: Arc<Sound>,
    /// Its gain, 1.0 for as recorded.
    #[serde(serialize_with = "exact_gain", deserialize_with = "read_gain")]
    pub gain: f32,
}

fn sound_id<S: Serializer>(sound: &Arc<Sound>, serializer: S) -> Result<S::Ok, S::Error> {
    sound.id().serialize(serializer)
}

fn silent_sound<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Arc<Sound>, D::Error> {
    SoundId::deserialize(deserializer).map(|id| Arc::new(Sound::silent(id)))
}

/// A gain [`exact_gain`] wrote, which was an `f32`.
#[expect(
    clippy::as_conversions,
    clippy::cast_possible_truncation,
    reason = "the number was an `f32` when it was written"
)]
fn read_gain<'de, D: Deserializer<'de>>(deserializer: D) -> Result<f32, D::Error> {
    f64::deserialize(deserializer).map(|gain| gain as f32)
}

/// Written as the `f64` it is, whose text reads back as the same number.
#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "the shape serde calls it by"
)]
fn exact_gain<S: Serializer>(gain: &f32, serializer: S) -> Result<S::Ok, S::Error> {
    f64::from(*gain).serialize(serializer)
}

impl PartialEq for SoundCue {
    fn eq(&self, other: &Self) -> bool {
        self.indication == other.indication
            && self.sound.id() == other.sound.id()
            && self.gain.to_bits() == other.gain.to_bits()
    }
}

impl Eq for SoundCue {}

/// What a synthesizer is asked to speak: the flattened form of one
/// utterance, after the theme (decision D12) and before synthesis. Plain
/// data, so it can cross a process, Wasm, or network boundary unchanged.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SpeechSequence {
    /// The utterance this is.
    pub utterance: UtteranceId,
    /// The trace this speech belongs to.
    pub trace_id: TraceId,
    /// BCP 47 language tag, when known; drivers pick a matching voice when
    /// they can.
    pub language: Option<String>,
    /// Text and commands, in order.
    pub items: Vec<SpeechItem>,
}

impl SpeechSequence {
    /// The sequence's text alone, every text item joined in order with a
    /// single space where neither side of the join already has whitespace
    /// (say-all's text runs on across a mark with its own space), with each
    /// sound in its place as `sound:` and its indication's id (`sound:
    /// spelling-error`): what is reported as queued, so the control plane
    /// and the end-to-end suite see sounds in the stream like words, not
    /// what is synthesized.
    #[must_use]
    pub fn text(&self) -> String {
        Self::text_of(self.items.iter().filter_map(|item| match item {
            SpeechItem::Sound(cue) => Some(format!("sound: {}", cue.indication)),
            SpeechItem::Text(_)
            | SpeechItem::Character(_)
            | SpeechItem::Break { .. }
            | SpeechItem::Mark(_)
            | SpeechItem::Pitch(_) => item.words().map(Cow::into_owned),
        }))
    }

    /// [`text`](Self::text) of its `words`, its texts and sounds in order, for
    /// a sequence read from its line, which holds no samples.
    pub fn text_of(words: impl Iterator<Item = String>) -> String {
        let mut joined = String::new();
        for (index, words) in words.enumerate() {
            if index > 0
                && !joined.ends_with(char::is_whitespace)
                && !words.starts_with(char::is_whitespace)
            {
                joined.push(' ');
            }
            joined.push_str(&words);
        }
        joined
    }

    /// Whether the sequence holds any text to speak.
    #[must_use]
    pub fn has_text(&self) -> bool {
        self.items
            .iter()
            .filter_map(SpeechItem::words)
            .any(|words| !words.is_empty())
    }

    /// Whether a break stands before any text, so that the silence it begins
    /// with is meant to be heard (`nvda/source/nvwave.py` 526 to 535,
    /// `_onPreSpeak`).
    #[must_use]
    pub fn begins_with_break(&self) -> bool {
        let mut items = self.items.iter();
        items
            .find(|item| matches!(item, SpeechItem::Break { .. }) || item.words().is_some())
            .is_some_and(|first| matches!(first, SpeechItem::Break { .. }))
    }

    /// Whether the sequence holds any index mark.
    #[must_use]
    pub fn has_marks(&self) -> bool {
        self.items.iter().any(|item| item.mark().is_some())
    }
}

/// Error from a synth driver.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SynthError {
    /// The synthesizer cannot be initialized or has stopped working.
    Unavailable(String),
    /// A setting id or value the driver does not accept.
    Setting(String),
    /// Synthesis of one request failed.
    Synthesis(String),
}

impl fmt::Display for SynthError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unavailable(detail) => write!(f, "synthesizer unavailable: {detail}"),
            Self::Setting(detail) => write!(f, "synthesizer setting rejected: {detail}"),
            Self::Synthesis(detail) => write!(f, "synthesis failed: {detail}"),
        }
    }
}

impl std::error::Error for SynthError {}

/// Receives a driver's output during [`SynthDriver::speak`].
pub trait SynthSink {
    /// Accepts interleaved 16-bit PCM in `format`.
    ///
    /// A return of `ControlFlow::Break(())` tells the driver to stop
    /// synthesizing now: the utterance was cancelled or its audio cannot be
    /// played. The driver returns from `speak` promptly without pushing
    /// further audio.
    fn push_pcm(&mut self, format: PcmFormat, samples: &[i16]) -> ControlFlow<()>;

    /// Reports that the audio pushed so far reaches index mark `mark`: the
    /// mark sits between the last sample pushed and the next.
    fn index_reached(&mut self, mark: IndexMark);

    /// Whether the utterance has been cancelled, for a driver that works a
    /// while before it has audio to push: it can stop its synthesis early
    /// rather than learn of the cancel at its first push.
    fn is_cancelled(&self) -> bool;

    /// Has `wake` called, from whichever thread cancels, when the utterance
    /// is cancelled, and at once if it already is: for a driver that waits
    /// for its synthesizer, so the cancel itself ends its wait rather than
    /// the driver waking at intervals to check [`is_cancelled`](Self::is_cancelled).
    /// `wake` must not block. The default calls nothing.
    fn on_cancel(&mut self, wake: CancelWake) {
        let _ = wake;
    }
}

/// What a driver has called when its utterance is cancelled
/// ([`SynthSink::on_cancel`]).
pub type CancelWake = Box<dyn Fn() + Send + Sync>;

/// A speech synthesizer, whatever its origin: built-in, Wasm component, or
/// a synthesizer host process (decisions D12, D17 and D18).
///
/// Synchronous by contract. A synthesizer host calls `speak` on its one
/// thread; drivers block freely (`OneCore` blocks on `WinRT` internally) and
/// must not spawn threads of their own.
pub trait SynthDriver: Send {
    /// Stable identifier, used in config and the synthesizer list.
    fn id(&self) -> SynthId;

    /// The settings this driver supports, in display order, each at its
    /// current value: the settings GUI generates its controls from them.
    fn settings(&self) -> Vec<Setting>;

    /// Changes one setting, taking effect from the next `speak`.
    ///
    /// # Errors
    ///
    /// Returns [`SynthError::Setting`] for an unknown id or a value outside
    /// the setting's range.
    fn set_setting(&mut self, id: &SettingId, value: SettingValue) -> Result<(), SynthError>;

    /// Synthesizes one sequence, blocking until it finishes or the sink
    /// requests cancellation via `ControlFlow::Break`.
    ///
    /// # Errors
    ///
    /// Returns [`SynthError::Synthesis`] when the sequence cannot be
    /// produced; the utterance ends as failed and the pipeline carries on.
    fn speak(
        &mut self,
        sequence: &SpeechSequence,
        sink: &mut dyn SynthSink,
    ) -> Result<(), SynthError>;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A mark's number, which a synthesizer gives back, names that mark
    /// again, the last of each kind too; a number past either kind's last is
    /// no mark, never another mark's number cut to fit.
    #[test]
    fn a_marks_number_names_that_mark_alone() {
        for (mark, number) in [
            (IndexMark::Speech(SpeechMark::FIRST), 0),
            (IndexMark::Speech(SpeechMark(u32::MAX)), 0xffff_ffff),
            (IndexMark::Sound(0), 1 << 63),
            (IndexMark::Sound(u32::MAX), (1 << 63) | 0xffff_ffff),
        ] {
            assert_eq!(mark.number(), number);
            assert_eq!(IndexMark::from_number(number), Some(mark));
        }
        for number in [1 << 32, (1 << 63) | (1 << 32), u64::MAX] {
            assert_eq!(IndexMark::from_number(number), None, "{number:#x}");
        }
    }
}
