//! The observability seam for the speech pipeline.
//!
//! The pipeline reports each utterance's life through a [`SpeechEvents`]
//! observer: queued, its audio started, each index mark reached, and its one
//! ending. Everything after queuing is measured at playback by the audio
//! mixer. The control plane and latency probes implement this trait.

use std::time::Instant;

use serde::Serialize;
use verbatim_config::Indication;
use verbatim_model::{SpeechMark, TraceId, UtteranceEnding, UtteranceId};

use crate::driver::SynthTiming;
use crate::settings::{SettingId, SynthId};

/// Why speech is not all that was asked for, where only the log said so.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub enum SpeechFault<'a> {
    /// The synthesizer refused a setting, and keeps the value it had.
    SettingRefused {
        /// The synthesizer.
        synth: SynthId,
        /// The setting.
        setting: &'a SettingId,
        /// What it answered.
        why: String,
    },
    /// A synthesizer did not start, and the next is tried or the one before kept.
    Unstarted {
        /// The synthesizer.
        synth: &'a SynthId,
        /// What it was doing.
        step: &'a str,
        /// What went wrong.
        why: String,
    },
    /// The mixer did not play a sound: it refused it, or held it for an audio
    /// device that did not open.
    SoundUnplayed {
        /// The utterance it stands in, or the event's own number.
        utterance: UtteranceId,
        /// The id of the indication it reports.
        indication: &'a str,
        /// What went wrong.
        why: String,
    },
}

/// Receives pipeline milestones for each utterance.
///
/// Implementations must be cheap and non-blocking: they run on the
/// pipeline's own threads (the queue thread for
/// [`utterance_queued`](SpeechEvents::utterance_queued), and for an
/// utterance dropped before synthesis; the audio thread for the rest), and
/// any time spent here is time not spent speaking.
pub trait SpeechEvents: Send + Sync {
    /// An utterance has been rendered and placed on a priority lane. `text`
    /// is its rendered speech text.
    fn utterance_queued(&self, utterance: UtteranceId, trace_id: TraceId, text: &str, at: Instant);

    /// The utterance's first audio frame has played. `clocked` says
    /// whether the audio device's clock is to report it too
    /// ([`audio_heard`](Self::audio_heard)); without a clock this is the
    /// last report of the utterance's start.
    fn audio_started(&self, utterance: UtteranceId, trace_id: TraceId, clocked: bool, at: Instant);

    /// The audio device's own clock passed the utterance's first frame, at
    /// `at`, after [`audio_started`](Self::audio_started): reported only
    /// for a device with a clock, and not when playback stopped first.
    fn audio_heard(&self, _utterance: UtteranceId, _trace_id: TraceId, _at: Instant) {}

    /// Synthesis of the utterance has begun. The time since it was queued
    /// was spent waiting behind earlier speech.
    fn synthesis_started(&self, _utterance: UtteranceId, _trace_id: TraceId, _at: Instant) {}

    /// The synthesizer has given the utterance's first audio.
    fn synthesizer_audio(&self, _utterance: UtteranceId, _trace_id: TraceId, _at: Instant) {}

    /// The synthesizer's driver told how long the parts of its start took,
    /// just before its first audio ([`SynthTiming`]).
    fn synth_timing(&self, _utterance: UtteranceId, _trace_id: TraceId, _timing: SynthTiming) {}

    /// The utterance's first audio past leading silence has gone to the
    /// mixer.
    fn audio_to_mixer(&self, _utterance: UtteranceId, _trace_id: TraceId, _at: Instant) {}

    /// Playback has reached the mark `mark` in the utterance.
    fn mark_reached(
        &self,
        utterance: UtteranceId,
        trace_id: TraceId,
        mark: SpeechMark,
        at: Instant,
    ) {
        let _ = (utterance, trace_id, mark, at);
    }

    /// A sound was played at once for an event, outside any utterance
    /// (`SpeechManager::play`), reporting `indication`: what the
    /// control plane reports as `sound:` and the indication's id, as the
    /// queued text of an utterance names its sounds. Called on the thread
    /// that asked for the earcon.
    fn sound_played(&self, indication: Indication, at: Instant) {
        let _ = (indication, at);
    }

    /// Speech was paused where it was, `paused` true, or resumed, `paused`
    /// false, once the mixer has been told: by
    /// `SpeechControl::toggle_pause`, which Shift calls, or, for a resume,
    /// by a cancel ending the pause. Called on the queue thread, once per
    /// change.
    fn speech_paused(&self, paused: bool, at: Instant) {
        let _ = (paused, at);
    }

    /// An utterance carrying index marks was cut off before playback
    /// reached all of them: by any cancel, an interrupting utterance, a
    /// synthesizer switch, the focus moving on or a later key press's
    /// fence. `marks` are all the marks it carried, in order; those
    /// playback had reached were reported by
    /// [`mark_reached`](Self::mark_reached) before. Called once per such
    /// utterance, on the queue thread: after its
    /// [`utterance_ended`](Self::utterance_ended) for one cut before it was
    /// handed to the synthesizer, and in no fixed order with it for one the
    /// mixer ended, whose ending the mixer's thread reports. Never for one
    /// that completed or failed, nor for one with no marks.
    fn marks_cancelled(
        &self,
        utterance: UtteranceId,
        trace_id: TraceId,
        marks: &[SpeechMark],
        at: Instant,
    ) {
        let _ = (utterance, trace_id, marks, at);
    }

    /// An utterance carrying index marks failed in synthesis or audio
    /// output before playback reached all of them, reported as
    /// [`marks_cancelled`](Self::marks_cancelled) reports a cut one, on the
    /// same thread and terms. A failed utterance counts as heard, so
    /// whatever waited on its marks carries on past it.
    fn marks_failed(
        &self,
        utterance: UtteranceId,
        trace_id: TraceId,
        marks: &[SpeechMark],
        at: Instant,
    ) {
        let _ = (utterance, trace_id, marks, at);
    }

    /// Something kept speech from being all that was asked for. Called on the
    /// thread it happened on, never the audio thread.
    fn fault(&self, _fault: &SpeechFault<'_>) {}

    /// The utterance has ended, once, as `ending` says.
    fn utterance_ended(
        &self,
        utterance: UtteranceId,
        trace_id: TraceId,
        ending: &UtteranceEnding,
        at: Instant,
    );
}
