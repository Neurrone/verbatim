//! The synth driver contract.
//!
//! Deliberately synchronous: a driver's [`speak`](SynthDriver::speak) blocks
//! on its own dedicated synth thread, pushing PCM into a [`SynthSink`] and
//! honoring cooperative cancellation through the sink's return value. This
//! shape maps one-to-one onto a Wasm component world later (an exported
//! `speak` calling host imports for PCM and index marks) and onto the
//! synthesizer host process (decision D18) — Verbatim owns all threading, a
//! driver owns none.
//!
//! A driver only produces PCM and never plays it (decision D17): when an
//! utterance has been heard, and when playback reaches each index mark, is
//! measured by the audio mixer, for every driver alike.

use std::fmt;
use std::ops::ControlFlow;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use serde::{Deserialize, Deserializer, Serialize, Serializer};
use verbatim_audio::{PcmFormat, Sound, SoundId};
use verbatim_model::{SpeechMark, TraceId, UtteranceId};

use verbatim_model::synth::{SettingDescriptor, SettingId, SettingValue, SynthId};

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
    /// A point to report when playback reaches it.
    Mark(IndexMark),
    /// Speak what follows with the pitch setting raised (or lowered) by
    /// this much from its configured value; `0` returns to it. Only a
    /// driver whose [`SynthDriver::changes_pitch`] is `true` receives these;
    /// for any other, the manager splits the sequence at them and changes
    /// the driver's `pitch` setting between the pieces.
    Pitch(i32),
    /// A sound that starts when playback reaches this place and plays on
    /// over the speech that follows, ended with the utterance (decision
    /// D17). A driver never sees one: the speech manager places it in the
    /// mixer itself. It is written as which it is, and read back as that
    /// sound with no samples.
    Sound(SoundCue),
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
        let mut joined = String::new();
        let words = self.items.iter().filter_map(|item| match item {
            SpeechItem::Text(text) => Some(text.clone()),
            SpeechItem::Sound(cue) => Some(format!("sound: {}", cue.indication)),
            SpeechItem::Mark(_) | SpeechItem::Pitch(_) => None,
        });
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
            .any(|item| matches!(item, SpeechItem::Text(text) if !text.is_empty()))
    }

    /// Whether the sequence holds any index mark.
    #[must_use]
    pub fn has_marks(&self) -> bool {
        self.items
            .iter()
            .any(|item| matches!(item, SpeechItem::Mark(_)))
    }

    /// The sequence's index marks, in order.
    #[must_use]
    pub fn marks(&self) -> Vec<IndexMark> {
        self.items
            .iter()
            .filter_map(|item| match item {
                SpeechItem::Mark(mark) => Some(*mark),
                SpeechItem::Text(_) | SpeechItem::Pitch(_) | SpeechItem::Sound(_) => None,
            })
            .collect()
    }

    /// The marks of the utterance's own among them, in order.
    #[must_use]
    pub fn speech_marks(&self) -> Vec<SpeechMark> {
        let marks = self.marks().into_iter();
        marks
            .filter_map(|mark| match mark {
                IndexMark::Speech(mark) => Some(mark),
                IndexMark::Sound(_) => None,
            })
            .collect()
    }

    /// The sequence with its pitch changes left out.
    #[must_use]
    pub fn without_pitch_changes(&self) -> Self {
        self.with_items(
            self.items
                .iter()
                .filter(|item| !matches!(item, SpeechItem::Pitch(_)))
                .cloned()
                .collect(),
        )
    }

    /// Whether the sequence holds any pitch change.
    #[must_use]
    pub fn has_pitch_changes(&self) -> bool {
        self.items
            .iter()
            .any(|item| matches!(item, SpeechItem::Pitch(_)))
    }

    /// Splits the sequence at its marks when `at_marks`, and at its pitch
    /// changes when `at_pitch`: each piece is followed by the item that
    /// ended it, and the last piece by none. Items not split at stay in
    /// their pieces.
    #[must_use]
    pub fn split(&self, at_marks: bool, at_pitch: bool) -> Vec<(Self, Option<Boundary>)> {
        let mut pieces = Vec::new();
        let mut items = Vec::new();
        for item in &self.items {
            match item {
                SpeechItem::Mark(mark) if at_marks => {
                    pieces.push((
                        self.with_items(std::mem::take(&mut items)),
                        Some(Boundary::Mark(*mark)),
                    ));
                }
                SpeechItem::Pitch(offset) if at_pitch => {
                    pieces.push((
                        self.with_items(std::mem::take(&mut items)),
                        Some(Boundary::Pitch(*offset)),
                    ));
                }
                other @ (SpeechItem::Text(_)
                | SpeechItem::Mark(_)
                | SpeechItem::Pitch(_)
                | SpeechItem::Sound(_)) => items.push(other.clone()),
            }
        }
        pieces.push((self.with_items(items), None));
        pieces
    }

    fn with_items(&self, items: Vec<SpeechItem>) -> Self {
        Self {
            utterance: self.utterance,
            trace_id: self.trace_id,
            language: self.language.clone(),
            items,
        }
    }
}

/// The item a piece of a split sequence ends at ([`SpeechSequence::split`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Boundary {
    /// An index mark.
    Mark(IndexMark),
    /// A pitch change, as [`SpeechItem::Pitch`] holds it.
    Pitch(i32),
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

/// How long the parts of a synthesizer's start took, for a driver that can
/// tell them apart, as a synthesizer host's driver can:
/// the request made and
/// written, its trip to the host, the host's synthesizer to its first
/// chunk, and that chunk's trip back. Each in microseconds; together they
/// are the span from synthesis started to the synthesizer's first audio.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct SynthTiming {
    /// From the driver asked to speak to its request's write beginning.
    pub request_us: u64,
    /// From the request's write beginning to the host having read it.
    pub to_host_us: u64,
    /// From the host taking the request to its synthesizer's first chunk.
    pub first_chunk_us: u64,
    /// From the host beginning to write the first chunk to the driver
    /// handling it, on the thread it speaks on, which reads the pipe itself.
    pub return_us: u64,
}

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

    /// Reports how long the parts of the synthesizer's start took, before
    /// the first audio is pushed, by a driver that can tell them apart.
    fn synth_timing(&mut self, timing: SynthTiming) {
        let _ = timing;
    }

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

/// An utterance's cancellation: a flag, and the waker the driver speaking it registered through
/// [`SynthSink::on_cancel`], called once, from whichever thread cancels,
/// as the flag is set, so a driver waiting for its synthesizer or its host
/// learns of the cancel at once instead of by waking at intervals to look.
/// A sink keeps one per utterance and answers
/// [`is_cancelled`](SynthSink::is_cancelled) and
/// [`on_cancel`](SynthSink::on_cancel) from it.
#[derive(Default)]
pub struct CancelToken {
    state: Mutex<Cancel>,
}

/// A token's flag and its waker, under one lock, so whether to wake at
/// once is decided by reading the flag in the same hold that registers the
/// waker.
#[derive(Default)]
struct Cancel {
    cancelled: bool,
    wake: Option<CancelWake>,
}

impl CancelToken {
    /// A token not yet cancelled, with no waker.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Cancel> {
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Cancels, and calls the waker registered, if any, once, after letting
    /// go of the lock. Never blocks beyond the waker's own call, which must
    /// not block.
    pub fn cancel(&self) {
        let wake = {
            let mut state = self.lock();
            state.cancelled = true;
            state.wake.take()
        };
        if let Some(wake) = wake {
            wake();
        }
    }

    /// Whether [`cancel`](Self::cancel) has been called.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.lock().cancelled
    }

    /// Registers `wake`, replacing any waker registered before, or calls
    /// it at once, after letting go of the lock, if the token is already
    /// cancelled.
    pub fn on_cancel(&self, wake: CancelWake) {
        let mut state = self.lock();
        if state.cancelled {
            drop(state);
            wake();
        } else {
            state.wake = Some(wake);
        }
    }
}

/// A speech synthesizer, whatever its origin: built-in, Wasm component, or
/// a synthesizer host process (decisions D12, D17 and D18).
///
/// Synchronous by contract. Verbatim calls `speak` on a dedicated synth
/// thread and never on an event, reducer, or GUI thread; drivers block
/// freely (`OneCore` blocks on `WinRT` internally) and must not spawn
/// threads of their own.
pub trait SynthDriver: Send {
    /// Stable identifier, used in config and the synthesizer list.
    fn id(&self) -> SynthId;

    /// The settings this driver supports, in display order — the source the
    /// settings GUI generates its controls from.
    fn supported_settings(&self) -> Vec<SettingDescriptor>;

    /// The current value of one setting, or `None` for an unknown id.
    fn setting(&self, id: &SettingId) -> Option<SettingValue>;

    /// Changes one setting, taking effect from the next `speak`.
    ///
    /// # Errors
    ///
    /// Returns [`SynthError::Setting`] for an unknown id or a value outside
    /// the descriptor's range.
    fn set_setting(&mut self, id: &SettingId, value: SettingValue) -> Result<(), SynthError>;

    /// Changes one setting to its saved value as the driver is started,
    /// giving up at `give_up_at` if it is given. A driver that waits for
    /// another process gives that process up then, or when it is lost, and
    /// starts no other for the rest of the saved settings.
    ///
    /// # Errors
    ///
    /// Returns [`SynthError::Setting`] for a value refused, which leaves the
    /// driver usable; any other error means that its start failed.
    fn set_saved_setting(
        &mut self,
        id: &SettingId,
        value: SettingValue,
        _give_up_at: Option<Instant>,
    ) -> Result<(), SynthError> {
        self.set_setting(id, value)
    }

    /// Whether the driver reports each index mark at its exact place in its
    /// audio. When it cannot, the speech manager splits sequences at their
    /// marks and speaks the pieces one after another, so every mark is
    /// still exact (decision D17); a driver that says `false` never sees a
    /// mark.
    fn places_marks(&self) -> bool;

    /// Whether the driver speaks a [`SpeechItem::Pitch`] itself, changing
    /// pitch within one synthesis as NVDA's drivers do. When it cannot, the
    /// speech manager splits the sequence at pitch changes and changes the
    /// driver's `pitch` setting between the pieces, which can leave a short
    /// pause; a driver that says `false` never sees a pitch change.
    fn changes_pitch(&self) -> bool {
        false
    }

    /// Synthesizes one sequence, blocking until it finishes or the sink
    /// requests cancellation via `ControlFlow::Break`. Its values may change
    /// meanwhile by themselves, as a hosted driver's do when a new host,
    /// started in place of one that ended, refuses a value:
    /// [`setting`](Self::setting) then gives the new one.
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
    use std::num::{NonZeroU32, NonZeroU64};

    use verbatim_model::Origin;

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

    /// The trace of every utterance here: no test reads it.
    const TRACE: TraceId = TraceId::new(Origin::Core(NonZeroU32::MIN), NonZeroU64::MIN);

    #[test]
    fn splitting_at_marks_keeps_each_mark_after_the_text_before_it() {
        let sequence = SpeechSequence {
            utterance: UtteranceId(1),
            trace_id: TRACE,
            language: None,
            items: vec![
                SpeechItem::Text("one".to_owned()),
                SpeechItem::Mark(IndexMark::Speech(SpeechMark(1))),
                SpeechItem::Text("two".to_owned()),
                SpeechItem::Mark(IndexMark::Speech(SpeechMark(2))),
            ],
        };
        let pieces: Vec<(String, Option<Boundary>)> = sequence
            .split(true, false)
            .into_iter()
            .map(|(piece, mark)| (piece.text(), mark))
            .collect();
        assert_eq!(
            pieces,
            vec![
                (
                    "one".to_owned(),
                    Some(Boundary::Mark(IndexMark::Speech(SpeechMark(1))))
                ),
                (
                    "two".to_owned(),
                    Some(Boundary::Mark(IndexMark::Speech(SpeechMark(2))))
                ),
                (String::new(), None),
            ]
        );
    }

    #[test]
    fn text_items_are_joined_by_one_space() {
        let sequence = SpeechSequence {
            utterance: UtteranceId(1),
            trace_id: TRACE,
            language: None,
            items: vec![
                SpeechItem::Text("one".to_owned()),
                SpeechItem::Text("two ".to_owned()),
                SpeechItem::Mark(IndexMark::Speech(SpeechMark(1))),
                SpeechItem::Text("three".to_owned()),
            ],
        };
        assert_eq!(sequence.text(), "one two three");
    }
}
