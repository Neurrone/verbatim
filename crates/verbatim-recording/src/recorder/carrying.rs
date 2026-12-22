//! The lines of each kind of [`Carrier`] whose content is this format's:
//! the keyboard hook's keys, speech's observations, the guardian's lines and
//! a thread's part. The kinds are declared, with who holds each, in
//! `verbatim-windows-calls` ([`carrier`]).

use std::num::NonZeroU64;

use verbatim_windows_calls::api::carrier;

use super::{Checkpoints, Recorder};
use crate::line::{
    ExitLine, GenerationLine, Json, KeyRecord, Kind, PartName, Pass, Recorded, Synth,
};

/// A [`carrier::Carrier`] that writes through a process's recorder, which no
/// holder of one reaches:
///
/// ```compile_fail,E0061
/// use verbatim_recording::recorder::{Carrier, Recorder, carrier::Keys};
/// fn reached(keys: Carrier<Keys>) -> &'static Recorder {
///     keys.recorder()
/// }
/// ```
pub type Carrier<K> = carrier::Carrier<K, Recorder>;

/// This crate's key to the recorder a [`Carrier`] writes through.
#[derive(Debug)]
pub struct Own(());

impl carrier::Owned for Recorder {
    type Own = Own;
}

/// A line of speech's, the synthesizer's or the audio device's, which no
/// reducer takes back.
#[derive(Clone, Debug, PartialEq)]
pub enum Observed {
    /// An utterance's start, mark, end or cut.
    Speech(Recorded),
    /// The synthesizer link.
    Synth(Synth),
    /// The audio device.
    Device(Recorded),
    /// An audio pass.
    Pass(Pass),
}

impl Observed {
    /// The line's kind.
    fn into_kind(self) -> Kind {
        match self {
            Self::Speech(speech) => Kind::Speech(speech),
            Self::Synth(synth) => Kind::Synth(synth),
            Self::Device(device) => Kind::Device(device),
            Self::Pass(pass) => Kind::Pass(pass),
        }
    }
}

/// The keyboard hook's lines, written on Core's thread, never the hook's,
/// whose [`HookStamp`](carrier::HookStamp) writes none:
///
/// ```compile_fail,E0599
/// use verbatim_recording::recorder::{KeyLines as _, carrier::HookStamp};
/// HookStamp.lost(std::num::NonZeroU64::MIN);
/// ```
pub trait KeyLines {
    /// Writes a key's record, built only when the process records; one that
    /// cannot be written stops recording.
    fn key(&self, record: impl FnOnce() -> Result<KeyRecord, serde_json::Error>);

    /// Takes `count` records the hook dropped while their ring was full
    /// ([`Recorder::lost`]): a `gap` in a ring, the log's end in segments.
    fn lost(&self, count: NonZeroU64);
}

/// The ring the keyboard hook's records cross, as a log ended by its loss
/// names it.
const KEY_RING: &str = "the keyboard hook's records";

/// The ring the audio thread's passes cross, as a log ended by its loss
/// names it.
const PASS_RING: &str = "the audio thread's passes";

impl KeyLines for Carrier<carrier::Keys> {
    fn key(&self, record: impl FnOnce() -> Result<KeyRecord, serde_json::Error>) {
        self.recorder(&Own(())).observed(|| record().map(Kind::Key));
    }

    fn lost(&self, count: NonZeroU64) {
        self.recorder(&Own(())).lost(count, KEY_RING);
    }
}

/// Speech's lines.
pub trait SpeechLines {
    /// Writes an observation, built only when the process records; content
    /// that cannot be written stops recording.
    fn observe(&self, line: impl FnOnce() -> Result<Observed, serde_json::Error>);

    /// Takes `count` records the audio thread dropped while their ring was
    /// full ([`Recorder::lost`]): a `gap` in a ring, the log's end in
    /// segments.
    fn lost(&self, count: NonZeroU64);
}

impl SpeechLines for Carrier<carrier::Speech> {
    fn observe(&self, line: impl FnOnce() -> Result<Observed, serde_json::Error>) {
        self.recorder(&Own(()))
            .observed(|| line().map(Observed::into_kind));
    }

    fn lost(&self, count: NonZeroU64) {
        self.recorder(&Own(())).lost(count, PASS_RING);
    }
}

/// The guardian's lines, each built only when it records.
pub trait GuardianLines {
    /// Writes a Core generation's start or end.
    fn generation(&self, line: impl FnOnce() -> GenerationLine);

    /// Writes a process's exit code.
    fn exit(&self, line: impl FnOnce() -> ExitLine);
}

impl GuardianLines for Carrier<carrier::Guardian> {
    fn generation(&self, line: impl FnOnce() -> GenerationLine) {
        self.recorder(&Own(()))
            .observed(|| Ok(Kind::Generation(line())));
    }

    fn exit(&self, line: impl FnOnce() -> ExitLine) {
        self.recorder(&Own(())).observed(|| Ok(Kind::Exit(line())));
    }
}

/// A thread's checkpoint.
pub trait Parts {
    /// Whether a checkpoint is due: the sink took half its window or more
    /// since the last root part or failed attempt (`docs/design/trace.md`,
    /// "3. Checkpoints"). A load of one count, with no lock;
    /// [`Checkpoints::Never`] while the process does not record, once its
    /// recording stopped, and for a sink that keeps every line.
    #[must_use]
    fn due(&self) -> Checkpoints<'static>;

    /// Writes the part `name`, holding `state`, which the root part numbered
    /// `root` named:
    /// a reader's worker's or registration thread's, on that thread, at its
    /// `Checkpoint` item. Its number; none while the process does not
    /// record, once its recording stopped, or when the line was lost.
    #[must_use]
    fn part(&self, name: PartName, root: NonZeroU64, state: Json) -> Option<NonZeroU64>;
}

impl Parts for Carrier<carrier::Part> {
    fn due(&self) -> Checkpoints<'static> {
        self.recorder(&Own(())).checkpoint_due()
    }

    fn part(&self, name: PartName, root: NonZeroU64, state: Json) -> Option<NonZeroU64> {
        self.recorder(&Own(())).part(name, root, state)
    }
}
