//! What waits for an earcon or a queued utterance, and the observer that tells
//! it.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Instant;

use crossbeam_channel::{Receiver, Sender, unbounded};
use verbatim_config::Indication;
use verbatim_model::{SpeechMark, TraceId, UtteranceEnding, UtteranceId};

use crate::driver::SynthTiming;
use crate::events::{SpeechEvents, SpeechFault};

/// An event's sound and words, to wait on until they have been heard.
/// Sendable, so one thread can play it and another wait.
pub struct EarconHeard {
    ending: Sender<UtteranceId>,
    ended: Receiver<UtteranceId>,
    waiting: Vec<UtteranceId>,
    waiters: Arc<Waiters>,
}

impl EarconHeard {
    /// What waits for nothing yet.
    pub(super) fn new(waiters: Arc<Waiters>) -> Self {
        let (ending, ended) = unbounded();
        Self {
            ending,
            ended,
            waiting: Vec::new(),
            waiters,
        }
    }

    /// Has it wait for `utterance`, which is about to be handed on.
    pub(super) fn wait_for(&mut self, utterance: UtteranceId) {
        self.waiters.wait_for(utterance, self.ending.clone());
        self.waiting.push(utterance);
    }

    /// Waits until the event's sound has played to its end and its words,
    /// if any, have been spoken, or until `deadline`. Returns `false` when
    /// the deadline passed first.
    #[must_use]
    pub fn wait_until(self, deadline: Instant) -> bool {
        let heard = self
            .waiting
            .iter()
            .all(|_| self.ended.recv_deadline(deadline).is_ok());
        for id in &self.waiting {
            self.waiters.forget(*id);
        }
        heard
    }
}

/// What is to be done as something handed on ends: the utterances someone
/// waits for, each with where to say it has ended, and the events' sounds.
#[derive(Default)]
pub(super) struct Waiters(Mutex<Awaited>);

#[derive(Default)]
struct Awaited {
    waiting: HashMap<UtteranceId, Sender<UtteranceId>>,
    /// The indication of each event's sound the mixer has, to tell it unplayed.
    sounds: HashMap<UtteranceId, String>,
}

impl Waiters {
    /// Notes `sound`, of `indication`, which is about to be handed on.
    pub(super) fn sound(&self, sound: UtteranceId, indication: String) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .sounds
            .insert(sound, indication);
    }

    /// Forgets the event's sound `sound`, which has ended: its indication.
    pub(super) fn sound_ended(&self, sound: UtteranceId) -> Option<String> {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .sounds
            .remove(&sound)
    }

    /// Says on `ended` when `utterance` ends.
    pub(super) fn wait_for(&self, utterance: UtteranceId, ended: Sender<UtteranceId>) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .waiting
            .insert(utterance, ended);
    }

    /// Stops waiting for `utterance`.
    fn forget(&self, utterance: UtteranceId) {
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .waiting
            .remove(&utterance);
    }

    /// `utterance` has ended: tells whoever waits for it. Cheap, as the
    /// mixer's delivery thread calls it.
    pub(super) fn ended(&self, utterance: UtteranceId) {
        let waiter = self
            .0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .waiting
            .remove(&utterance);
        if let Some(waiter) = waiter {
            let _ = waiter.send(utterance);
        }
    }
}

/// The observer the pipeline reports to: the configured one, with every
/// ending also passed to the [`Waiters`].
pub(super) struct Observer {
    pub(super) inner: Arc<dyn SpeechEvents>,
    pub(super) waiters: Arc<Waiters>,
}

impl SpeechEvents for Observer {
    fn utterance_queued(&self, utterance: UtteranceId, trace_id: TraceId, text: &str, at: Instant) {
        self.inner.utterance_queued(utterance, trace_id, text, at);
    }

    fn audio_started(&self, utterance: UtteranceId, trace_id: TraceId, clocked: bool, at: Instant) {
        self.inner.audio_started(utterance, trace_id, clocked, at);
    }

    fn audio_heard(&self, utterance: UtteranceId, trace_id: TraceId, at: Instant) {
        self.inner.audio_heard(utterance, trace_id, at);
    }

    fn synthesis_started(&self, utterance: UtteranceId, trace_id: TraceId, at: Instant) {
        self.inner.synthesis_started(utterance, trace_id, at);
    }

    fn synthesizer_audio(&self, utterance: UtteranceId, trace_id: TraceId, at: Instant) {
        self.inner.synthesizer_audio(utterance, trace_id, at);
    }

    fn synth_timing(&self, utterance: UtteranceId, trace_id: TraceId, timing: SynthTiming) {
        self.inner.synth_timing(utterance, trace_id, timing);
    }

    fn audio_to_mixer(&self, utterance: UtteranceId, trace_id: TraceId, at: Instant) {
        self.inner.audio_to_mixer(utterance, trace_id, at);
    }

    fn mark_reached(
        &self,
        utterance: UtteranceId,
        trace_id: TraceId,
        mark: SpeechMark,
        at: Instant,
    ) {
        self.inner.mark_reached(utterance, trace_id, mark, at);
    }

    fn sound_played(&self, indication: Indication, at: Instant) {
        self.inner.sound_played(indication, at);
    }

    fn fault(&self, fault: &SpeechFault<'_>) {
        self.inner.fault(fault);
    }

    fn speech_paused(&self, paused: bool, at: Instant) {
        self.inner.speech_paused(paused, at);
    }

    fn utterance_ended(
        &self,
        utterance: UtteranceId,
        trace_id: TraceId,
        ending: &UtteranceEnding,
        at: Instant,
    ) {
        self.inner.utterance_ended(utterance, trace_id, ending, at);
        self.waiters.ended(utterance);
    }

    fn marks_cancelled(
        &self,
        utterance: UtteranceId,
        trace_id: TraceId,
        marks: &[SpeechMark],
        at: Instant,
    ) {
        self.inner.marks_cancelled(utterance, trace_id, marks, at);
    }

    fn marks_failed(
        &self,
        utterance: UtteranceId,
        trace_id: TraceId,
        marks: &[SpeechMark],
        at: Instant,
    ) {
        self.inner.marks_failed(utterance, trace_id, marks, at);
    }
}
