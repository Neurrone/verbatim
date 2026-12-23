//! The queue thread: the lanes, what is handed on, and what a cancel ends.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::Instant;

use crossbeam_channel::Sender;
use verbatim_audio::SourceControl;
use verbatim_log::{self as log, Category, SpanKind};
use verbatim_model::{KeySeq, SpeechMark, SpeechPriority, TraceId, UtteranceEnding, UtteranceId};
use verbatim_recording::recorder::{Carrier, carrier};

use super::control::{QueueEvent, Waiting};
use super::synth::{Job, SynthCommand};
use crate::driver::{CancelToken, SpeechSequence};
use crate::events::SpeechEvents;
use crate::inbox::{QueueItem, SpeechInboxTaker};

/// The queue thread: owns the priority lanes and dispatches one job at a
/// time to the synth thread.
pub(super) struct QueueThread {
    synth_tx: Sender<SynthCommand>,
    /// The speech source's cancel generation and pause.
    control: SourceControl,
    events: Arc<dyn SpeechEvents>,
    next_lane: VecDeque<Waiting>,
    queued_lane: VecDeque<Waiting>,
    /// The cancellation flag of the job the synth thread is working on.
    in_flight: Option<Arc<CancelToken>>,
    /// Utterances handed to the synth thread and the mixer whose ending
    /// has not been reported yet, oldest first, for dropping speech.
    handed_on: VecDeque<UtteranceId>,
    /// Speech is paused.
    paused: bool,
    /// The number of the latest key press that cancelled speech: speech
    /// an earlier key press caused is dropped when it arrives.
    cancelled_through: KeySeq,
    /// Utterances with index marks handed to the synth thread and the
    /// mixer whose ending has not come yet, with their trace and marks, so
    /// a cut one is reported ([`SpeechEvents::marks_cancelled`]).
    marked: HashMap<UtteranceId, (TraceId, Vec<SpeechMark>)>,
}

impl QueueThread {
    /// A queue thread with nothing waiting, speaking through `synth_tx`
    /// into the source `control` cancels and pauses.
    pub(super) fn new(
        synth_tx: Sender<SynthCommand>,
        control: SourceControl,
        events: Arc<dyn SpeechEvents>,
    ) -> Self {
        Self {
            synth_tx,
            control,
            events,
            next_lane: VecDeque::new(),
            queued_lane: VecDeque::new(),
            in_flight: None,
            handed_on: VecDeque::new(),
            paused: false,
            cancelled_through: KeySeq::NONE_YET,
            marked: HashMap::new(),
        }
    }

    pub(super) fn run(mut self, taker: &mut dyn SpeechInboxTaker, by: Carrier<carrier::Speech>) {
        while let Some(QueueItem(event)) = taker.take() {
            match by.take(event) {
                QueueEvent::Speak(said)
                    if said.key.is_some_and(|key| key < self.cancelled_through) =>
                {
                    self.fenced_off(&said.sequence);
                }
                QueueEvent::Speak(said) => {
                    self.speak(said.utterance.priority, said.sequence);
                }
                QueueEvent::ApplySetting { id, value, change } => {
                    let _ = self
                        .synth_tx
                        .send(SynthCommand::SetSetting { id, value, change });
                }
                QueueEvent::Commit => {
                    let _ = self.synth_tx.send(SynthCommand::Commit);
                }
                QueueEvent::Revert => {
                    let _ = self.synth_tx.send(SynthCommand::Revert);
                }
                QueueEvent::Settle(done) => {
                    let _ = self.synth_tx.send(SynthCommand::Settle(done));
                }
                QueueEvent::SwitchSynth { id, reply } => {
                    // Silence current speech so the switch, and its reply,
                    // do not wait behind a long utterance.
                    self.cancel_everything();
                    let _ = self.synth_tx.send(SynthCommand::Switch { id, reply });
                }
                QueueEvent::SynthFinished => {
                    self.in_flight = None;
                    self.pump();
                }
                QueueEvent::Cancel(key) => {
                    if let Some(key) = key {
                        self.cancelled_through = self.cancelled_through.max(key);
                    }
                    self.cancel_everything();
                }
                QueueEvent::TogglePause => {
                    self.paused = !self.paused;
                    self.control.pause(self.paused);
                    self.report_pause();
                }
                QueueEvent::Drop(ids) => self.drop_utterances(&ids),
                QueueEvent::Ended(id, ending) => {
                    self.handed_on.retain(|handed| *handed != id);
                    let failed = matches!(ending, UtteranceEnding::Failed(_));
                    if let Some((trace_id, marks)) = self.marked.remove(&id) {
                        match ending {
                            UtteranceEnding::Completed => {}
                            UtteranceEnding::Cancelled => {
                                self.report_marks_cancelled(id, trace_id, &marks, Instant::now());
                            }
                            UtteranceEnding::Failed(_) => {
                                self.events
                                    .marks_failed(id, trace_id, &marks, Instant::now());
                            }
                        }
                    }
                    if failed {
                        self.unpause_if_nothing_is_held();
                    }
                }
                QueueEvent::AfterQueued(done) => done(),
                QueueEvent::Shutdown => {
                    self.cancel_everything();
                    let _ = self.synth_tx.send(SynthCommand::Shutdown);
                    break;
                }
            }
        }
    }

    fn speak(&mut self, priority: SpeechPriority, sequence: SpeechSequence) {
        let id = sequence.utterance;
        let text = sequence.text();
        self.events
            .utterance_queued(id, sequence.trace_id, &text, Instant::now());
        log::under(SpanKind::Speech, sequence.trace_id, || {
            log::io!(
                Category::Speech,
                utterance = %id,
                priority = ?priority,
                "speaking {text:?}"
            );
        });
        // Speech arriving while paused cancels what was paused first, as
        // the key press that would otherwise have come first does.
        if self.paused {
            self.cancel_everything();
        }
        let waiting = Waiting { sequence };
        match priority {
            SpeechPriority::Interrupt => {
                self.cancel_everything();
                self.next_lane.push_back(waiting);
            }
            SpeechPriority::Next => self.next_lane.push_back(waiting),
            SpeechPriority::Queued => self.queued_lane.push_back(waiting),
        }
        self.pump();
    }

    /// Drops the utterances `ids`: those waiting end cancelled; when any
    /// was handed on, everything handed on is stopped.
    fn drop_utterances(&mut self, ids: &[UtteranceId]) {
        let named = |waiting: &Waiting| ids.contains(&waiting.sequence.utterance);
        let mut dropped = Vec::new();
        for lane in [&mut self.next_lane, &mut self.queued_lane] {
            let (out, kept): (VecDeque<_>, VecDeque<_>) = lane.drain(..).partition(named);
            *lane = kept;
            dropped.extend(out);
        }
        self.end_waiting(dropped);
        if self.handed_on.iter().any(|handed| ids.contains(handed)) {
            self.stop_handed_on();
        }
    }

    /// Stops everything handed to the synth thread and the mixer.
    fn stop_handed_on(&mut self) {
        // The generation first, so an utterance it ends is ended cancelled
        // even when the synthesizer's driver, woken by the cancel, returns
        // and has it finished: the synth thread's records after it saw the
        // token are ordered after the raised generation.
        self.control.cancel();
        if let Some(cancel) = &self.in_flight {
            cancel.cancel();
        }
        // Everything handed on has just been cancelled. The mixer reports
        // each ending a little later, on its own thread; until then these
        // must not be judged again, or a drop in between would stop speech
        // handed on since.
        self.handed_on.clear();
        self.unpause();
    }

    /// Ends an utterance an earlier key press caused that arrived after a
    /// later key press's cancel: announced as queued and at once as
    /// cancelled, unspoken, exactly as if it had come before the cancel.
    fn fenced_off(&self, sequence: &SpeechSequence) {
        let id = sequence.utterance;
        log::under(SpanKind::Speech, sequence.trace_id, || {
            log::debug!(
                Category::Speech,
                utterance = %id,
                cancelled_through = self.cancelled_through.get(),
                "utterance cancelled: a later key press cancelled speech before it arrived"
            );
        });
        let now = Instant::now();
        self.events
            .utterance_queued(id, sequence.trace_id, &sequence.text(), now);
        self.events
            .utterance_ended(id, sequence.trace_id, &UtteranceEnding::Cancelled, now);
        self.report_marks_cancelled(id, sequence.trace_id, &sequence.speech_marks(), now);
    }

    /// Reports waiting sequences cancelled.
    fn end_waiting(&self, waiting: impl IntoIterator<Item = Waiting>) {
        let now = Instant::now();
        for waiting in waiting {
            self.events.utterance_ended(
                waiting.sequence.utterance,
                waiting.sequence.trace_id,
                &UtteranceEnding::Cancelled,
                now,
            );
            self.report_marks_cancelled(
                waiting.sequence.utterance,
                waiting.sequence.trace_id,
                &waiting.sequence.speech_marks(),
                now,
            );
        }
    }

    /// Reports an utterance cut off before playback reached all its
    /// `marks`, when it has any.
    fn report_marks_cancelled(
        &self,
        id: UtteranceId,
        trace_id: TraceId,
        marks: &[SpeechMark],
        at: Instant,
    ) {
        if marks.is_empty() {
            return;
        }
        self.events.marks_cancelled(id, trace_id, marks, at);
    }

    fn unpause(&mut self) {
        if self.paused {
            self.paused = false;
            self.control.pause(false);
            self.report_pause();
        }
    }

    /// Ends a pause whose speech has all failed, as when no audio device can
    /// play it: it holds nothing that a resume could let on.
    fn unpause_if_nothing_is_held(&mut self) {
        if self.handed_on.is_empty() && self.next_lane.is_empty() && self.queued_lane.is_empty() {
            self.unpause();
        }
    }

    /// Reports the pause just applied to the mixer, or the resume.
    fn report_pause(&self) {
        log::debug!(Category::Speech, paused = self.paused, "speech paused");
        self.events.speech_paused(self.paused, Instant::now());
    }

    /// Hands the next sequence to the synth thread when it is idle, under
    /// the speech source's cancel generation now, which the synth thread
    /// registers it under; from here on the mixer owns its ending.
    fn pump(&mut self) {
        if self.in_flight.is_some() {
            return;
        }
        let Some(Waiting { sequence }) = self
            .next_lane
            .pop_front()
            .or_else(|| self.queued_lane.pop_front())
        else {
            return;
        };
        self.handed_on.push_back(sequence.utterance);
        if sequence.has_marks() {
            self.marked.insert(
                sequence.utterance,
                (sequence.trace_id, sequence.speech_marks()),
            );
        }
        let generation = self.control.generation();
        let cancel = Arc::new(CancelToken::new());
        self.in_flight = Some(Arc::clone(&cancel));
        let _ = self.synth_tx.send(SynthCommand::Job(Job {
            sequence,
            cancel,
            generation,
        }));
    }

    /// Cancels everything: the job being synthesized, every sequence waiting
    /// in a lane, and every utterance the mixer has not finished playing;
    /// and ends a pause.
    fn cancel_everything(&mut self) {
        let waiting = self
            .next_lane
            .drain(..)
            .chain(self.queued_lane.drain(..))
            .collect::<Vec<_>>();
        self.end_waiting(waiting);
        self.stop_handed_on();
    }
}
