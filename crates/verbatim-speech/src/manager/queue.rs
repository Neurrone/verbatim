//! The queue thread: the lanes, what is handed on, and what a cancel ends.

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::Instant;

use crossbeam_channel::Sender;
use verbatim_audio::SourceControl;
use verbatim_log::{self as log, Category, SpanKind};
use verbatim_model::{
    FocusNow, FocusValidity, KeySeq, SpeechMark, SpeechPriority, TraceId, Utterance,
    UtteranceEnding, UtteranceId,
};
use verbatim_recording::recorder::Recorder;

use super::control::{QueueEvent, Waiting};
use super::synth::{Job, SynthCommand};
use crate::driver::CancelToken;
use crate::events::SpeechEvents;
use crate::inbox::{QueueItem, SpeechInboxTaker};
use crate::theme::ThemePresenter;

/// The queue thread: owns the priority lanes and dispatches one job at a
/// time to the synth thread.
pub(super) struct QueueThread {
    synth_tx: Sender<SynthCommand>,
    /// The speech source's cancel generation and pause.
    control: SourceControl,
    events: Arc<dyn SpeechEvents>,
    theme: ThemePresenter,
    next_lane: VecDeque<Waiting>,
    queued_lane: VecDeque<Waiting>,
    /// The cancellation flag of the job the synth thread is working on.
    in_flight: Option<Arc<CancelToken>>,
    /// Utterances handed to the synth thread and the mixer whose ending
    /// has not been reported yet, oldest first, for dropping expired speech.
    handed_on: VecDeque<(UtteranceId, Option<FocusValidity>)>,
    /// Speech is paused.
    paused: bool,
    /// Where the focus was last reported, for judging waiting focus speech
    /// when its turn comes.
    focus_now: Option<FocusNow>,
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
        theme: ThemePresenter,
    ) -> Self {
        Self {
            synth_tx,
            control,
            events,
            theme,
            next_lane: VecDeque::new(),
            queued_lane: VecDeque::new(),
            in_flight: None,
            handed_on: VecDeque::new(),
            paused: false,
            focus_now: None,
            cancelled_through: KeySeq::NONE_YET,
            marked: HashMap::new(),
        }
    }

    pub(super) fn run(mut self, taker: &mut dyn SpeechInboxTaker, recorder: &'static Recorder) {
        while let Some(QueueItem(event)) = taker.take() {
            match recorder.take(event) {
                QueueEvent::Speak(id, utterance, key)
                    if key.is_some_and(|key| key < self.cancelled_through) =>
                {
                    self.fenced_off(id, &utterance);
                }
                QueueEvent::Speak(id, utterance, _) => self.speak(id, &utterance),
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
                QueueEvent::DropExpired(now) => self.drop_expired(*now),
                QueueEvent::Drop(ids) => self.drop_utterances(&ids),
                QueueEvent::Ended(id, ending) => {
                    self.handed_on.retain(|(handed, _)| *handed != id);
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

    fn speak(&mut self, id: UtteranceId, utterance: &Utterance) {
        let sequence = self.theme.flatten(utterance, id);
        let text = sequence.text();
        self.events
            .utterance_queued(id, sequence.trace_id, &text, Instant::now());
        log::under(SpanKind::Speech, sequence.trace_id, || {
            log::io!(
                Category::Speech,
                utterance = %id,
                priority = ?utterance.priority,
                "speaking {text:?}"
            );
        });
        // Speech arriving while paused cancels what was paused first, as
        // the key press that would otherwise have come first does.
        if self.paused {
            self.cancel_everything();
        }
        let waiting = Waiting {
            sequence,
            validity: utterance.validity,
        };
        match utterance.priority {
            SpeechPriority::Interrupt => {
                self.cancel_everything();
                self.next_lane.push_back(waiting);
            }
            SpeechPriority::Next => self.next_lane.push_back(waiting),
            SpeechPriority::Queued => self.queued_lane.push_back(waiting),
        }
        self.pump();
    }

    /// The focus moved. As NVDA does, only speech already handed on is
    /// judged now: when any of it no longer holds, everything handed on is
    /// stopped. Waiting speech is judged when its turn comes (`pump`),
    /// against where the focus is then.
    fn drop_expired(&mut self, now: FocusNow) {
        let expired = self
            .handed_on
            .iter()
            .any(|(_, validity)| validity.is_some_and(|validity| !validity.holds(&now)));
        self.focus_now = Some(now);
        if expired {
            self.stop_handed_on();
        }
    }

    /// Drops the utterances `ids`: those waiting end cancelled; when any
    /// was handed on, everything handed on is stopped, as for expired
    /// focus speech.
    fn drop_utterances(&mut self, ids: &[UtteranceId]) {
        let named = |waiting: &Waiting| ids.contains(&waiting.sequence.utterance);
        let mut dropped = Vec::new();
        for lane in [&mut self.next_lane, &mut self.queued_lane] {
            let (out, kept): (VecDeque<_>, VecDeque<_>) = lane.drain(..).partition(named);
            *lane = kept;
            dropped.extend(out);
        }
        self.end_waiting(dropped);
        if self
            .handed_on
            .iter()
            .any(|(handed, _)| ids.contains(handed))
        {
            self.stop_handed_on();
        }
    }

    /// Stops everything handed to the synth thread and the mixer.
    fn stop_handed_on(&mut self) {
        // The generation first, so an utterance it ends is ended cancelled
        // even when the synthesizer's driver, woken by the cancel, returns
        // and has it finished: the synth thread's records after it saw the
        // token are ordered after the raised generation
        // (`books/dev/src/explanation/design/ownership.md`).
        self.control.cancel();
        if let Some(cancel) = &self.in_flight {
            cancel.cancel();
        }
        // Everything handed on has just been cancelled. The mixer reports
        // each ending a little later, on its own thread; until then these
        // must not be judged again, or a focus change in between would
        // find them expired and stop speech handed on since.
        self.handed_on.clear();
        self.unpause();
    }

    /// Reports waiting sequences cancelled.
    /// Ends an utterance an earlier key press caused that arrived after a
    /// later key press's cancel: announced as queued and at once as
    /// cancelled, unspoken, exactly as if it had come before the cancel.
    fn fenced_off(&self, id: UtteranceId, utterance: &Utterance) {
        let sequence = self.theme.flatten(utterance, id);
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
        let Waiting { sequence, validity } = loop {
            let Some(waiting) = self
                .next_lane
                .pop_front()
                .or_else(|| self.queued_lane.pop_front())
            else {
                return;
            };
            // Focus speech whose focus has moved on is dropped when its turn
            // comes, as NVDA checks it before speaking it.
            let expired = waiting
                .validity
                .zip(self.focus_now.as_ref())
                .is_some_and(|(validity, now)| !validity.holds(now));
            if !expired {
                break waiting;
            }
            self.end_waiting([waiting]);
        };
        self.handed_on.push_back((sequence.utterance, validity));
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
