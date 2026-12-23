//! What the device has played of a source: its events told, its utterances
//! ended and their frames released.

use std::time::Instant;

use rtrb::Producer;
use verbatim_model::UtteranceEnding;

use super::{Kind, Pending, SourceState, Voice, VoiceState, voice_len};
use crate::PlaybackEvent;
use crate::mixer::records::Outbound;
use crate::numbers::u64_to_f64;

impl SourceState {
    /// The index in `data` of the first sample of source position
    /// `position`.
    pub(super) fn sample_index(&self, position: u64) -> usize {
        usize::try_from(position.saturating_sub(self.data_start))
            .unwrap_or(usize::MAX)
            .saturating_mul(self.channels)
    }

    /// The count of frames let go of, when frames were let go of since it
    /// was last taken: what the producer is to be told.
    pub(crate) fn take_release(&mut self) -> Option<u64> {
        std::mem::take(&mut self.released_now).then_some(self.released)
    }

    /// The count of frames let go of, taken whether or not any were let go
    /// of since: for the recovery path, which tells every producer.
    pub(crate) fn take_release_count(&mut self) -> u64 {
        self.released_now = false;
        self.released
    }

    /// Counts `frames` more frames let go of.
    pub(super) fn release_count(&mut self, frames: u64) {
        self.released = self.released.saturating_add(frames);
        self.released_now = true;
    }

    /// Retires every voice `which` picks.
    pub(super) fn retire_voices(&mut self, which: impl Fn(&Voice) -> bool) {
        for voice in &mut self.voices {
            if voice.state != VoiceState::Retired && which(voice) {
                voice.state = VoiceState::Retired;
            }
        }
    }

    /// Sends the frames of retired voices out while the ring has room;
    /// returns whether it sent any.
    pub(crate) fn flush_retired(&mut self, out: &mut Producer<Outbound>) -> bool {
        let mut sent = false;
        let mut index = 0;
        while let Some(voice) = self.voices.get(index) {
            if voice.state != VoiceState::Retired {
                index = index.saturating_add(1);
                continue;
            }
            if out.is_full() {
                break;
            }
            let voice = self.voices.swap_remove(index);
            let _ = out.push(Outbound::Sound(voice.sound));
            sent = true;
        }
        sent
    }

    /// Whether every voice has left: nothing retired waits for the ring.
    pub(crate) fn nothing_retired(&self) -> bool {
        self.voices
            .iter()
            .all(|voice| voice.state != VoiceState::Retired)
    }

    /// Whether events are still pending.
    pub(crate) fn events_pending(&self) -> bool {
        !self.events.is_empty()
    }

    /// The mix position of the frame at source position `position`, if it
    /// has been mixed and not yet released.
    fn mix_position(&self, position: u64) -> Option<u64> {
        self.segments
            .iter()
            .find(|segment| {
                position >= segment.source_start
                    && position < segment.source_start.saturating_add(segment.len)
            })
            .map(|segment| {
                segment
                    .mix_start
                    .saturating_add(position.saturating_sub(segment.source_start))
            })
    }

    /// Whether the frame at `position` has played.
    fn frame_played(&self, position: u64, played: u64) -> bool {
        if position < self.data_start {
            return true;
        }
        self.mix_position(position).is_some_and(|mix| mix < played)
    }

    /// Whether every frame before `position` has played.
    fn played_up_to(&self, position: u64, played: u64) -> bool {
        position <= self.data_start || self.frame_played(position.saturating_sub(1), played)
    }

    /// Retires the voices that have played to their end, ending the
    /// utterance of one that ends it, then reports every event whose moment
    /// has played, while the ring has room, then lets go of the frames that
    /// have played. `played` is how far the open stream has: with none open,
    /// nothing is reached, however little stands before it, and only what
    /// fires at once is reported. A start waits for the device's clock when
    /// `clocked`, the device having one. Returns whether it sent anything.
    pub(crate) fn fire(
        &mut self,
        source: usize,
        played: Option<u64>,
        clocked: bool,
        at: Instant,
        out: &mut Producer<Outbound>,
    ) -> bool {
        if let Some(played) = played {
            self.release_voices(played);
        }
        let mut sent = false;
        while let Some(pending) = self.events.front() {
            let due = match pending.kind {
                Kind::Start => {
                    played.is_some_and(|played| self.frame_played(pending.position, played))
                }
                Kind::Mark(_) | Kind::End => {
                    played.is_some_and(|played| self.played_up_to(pending.position, played))
                }
                Kind::Ended(_) | Kind::Unplayable(_) => true,
            };
            if !due || out.is_full() {
                break;
            }
            let Some(pending) = self.events.pop_front() else {
                break;
            };
            let event = match pending.kind {
                Kind::Start => {
                    let mix = self.mix_position(pending.position).filter(|_| {
                        clocked && self.awaiting_clock.len() < self.awaiting_clock.capacity()
                    });
                    if let Some(mix) = mix {
                        self.awaiting_clock
                            .push((pending.utterance, pending.trace_id, mix));
                    }
                    PlaybackEvent::Started {
                        utterance: pending.utterance,
                        trace_id: pending.trace_id,
                        clocked: mix.is_some(),
                    }
                }
                Kind::Mark(mark) => PlaybackEvent::Mark {
                    utterance: pending.utterance,
                    trace_id: pending.trace_id,
                    mark,
                },
                Kind::End => {
                    self.tracked
                        .retain(|tracked| tracked.utterance != pending.utterance);
                    PlaybackEvent::Ended {
                        utterance: pending.utterance,
                        trace_id: pending.trace_id,
                        ending: UtteranceEnding::Completed,
                    }
                }
                Kind::Ended(ending) => PlaybackEvent::Ended {
                    utterance: pending.utterance,
                    trace_id: pending.trace_id,
                    ending,
                },
                Kind::Unplayable(why) => {
                    let _ = out.push(Outbound::Unplayable {
                        source,
                        why,
                        utterance: pending.utterance,
                        trace_id: pending.trace_id,
                        at,
                    });
                    sent = true;
                    continue;
                }
            };
            let _ = out.push(Outbound::Event { source, event, at });
            sent = true;
        }
        if let Some(played) = played {
            self.release_frames(played);
        }
        sent
    }

    /// Retires voices that have played to their end, ending the utterance
    /// of one that ends it.
    fn release_voices(&mut self, played: u64) {
        let channels = self.channels;
        for voice in &mut self.voices {
            if let VoiceState::Playing { start } = voice.state
                && let Some(len) = voice_len(voice, channels)
                && start.saturating_add(len) <= played
            {
                if voice.ends
                    && let Some(utterance) = voice.utterance
                    && let Some(at) = self
                        .tracked
                        .iter()
                        .position(|tracked| tracked.utterance == utterance)
                {
                    let tracked = self.tracked.remove(at);
                    // As `end_now` does.
                    self.events.push_front(Pending {
                        position: 0,
                        utterance,
                        trace_id: tracked.trace_id,
                        kind: Kind::Ended(UtteranceEnding::Completed),
                    });
                }
                voice.state = VoiceState::Retired;
            }
        }
    }

    /// Lets go of frames that have played.
    fn release_frames(&mut self, played: u64) {
        let channels = self.channels;
        while let Some(segment) = self.segments.front_mut() {
            let done = played.saturating_sub(segment.mix_start).min(segment.len);
            if done == 0 {
                break;
            }
            let samples = usize::try_from(done)
                .unwrap_or(usize::MAX)
                .saturating_mul(channels);
            self.data.drain(..samples.min(self.data.len()));
            self.data_start = self.data_start.saturating_add(done);
            segment.source_start = segment.source_start.saturating_add(done);
            segment.mix_start = segment.mix_start.saturating_add(done);
            segment.len = segment.len.saturating_sub(done);
            let more = segment.len > 0;
            self.release_count(done);
            if more {
                break;
            }
            self.segments.pop_front();
        }
    }

    /// Forgets mixing done at or after mix position `played`, so those
    /// frames are mixed again: a voice not yet heard waits for its place
    /// again, and one partly heard goes on from where it was.
    pub(crate) fn rewind(&mut self, played: u64) {
        let channels = self.channels;
        for voice in &mut self.voices {
            if let VoiceState::Playing { start } = voice.state
                && let Some(len) = voice_len(voice, channels)
            {
                if start >= played {
                    voice.state = VoiceState::Waiting;
                } else {
                    let heard = played.saturating_sub(start).min(len);
                    voice.state = if heard == len {
                        VoiceState::Retired
                    } else {
                        VoiceState::Resume { heard }
                    };
                }
            }
        }
        while let Some(segment) = self.segments.back_mut() {
            if segment.mix_start >= played {
                self.mixed_end = self.mixed_end.saturating_sub(segment.len);
                self.segments.pop_back();
            } else {
                let keep = played.saturating_sub(segment.mix_start).min(segment.len);
                self.mixed_end = self
                    .mixed_end
                    .saturating_sub(segment.len.saturating_sub(keep));
                segment.len = keep;
                break;
            }
        }
    }

    /// The device's queue was discarded with mix position `played` heard:
    /// rewinds to it, and forgets the device's clock when the device ran,
    /// since it was stopped.
    pub(crate) fn discarded(&mut self, played: u64, ran: bool) {
        if ran {
            self.forget_clock();
        }
        self.rewind(played);
    }

    /// Discards every frame from source position `from` onward.
    pub(super) fn truncate(&mut self, from: u64) {
        let from = from.max(self.data_start);
        if from < self.write_end {
            let removed = self.write_end.saturating_sub(from);
            let keep = self.sample_index(from);
            self.data.truncate(keep);
            self.write_end = from;
            self.release_count(removed);
        }
        self.mixed_end = self.mixed_end.min(from);
    }

    /// Reports, while the ring has room, each start the device's clock,
    /// at mix position `clock`, has passed, and when: `age` before `at`,
    /// plus the frames since at `rate`. Returns whether it sent any.
    pub(crate) fn heard_by_clock(
        &mut self,
        source: usize,
        clock: u64,
        rate: f64,
        age: std::time::Duration,
        at: Instant,
        out: &mut Producer<Outbound>,
    ) -> bool {
        let mut sent = false;
        let mut index = 0;
        while let Some(&(utterance, trace_id, mix)) = self.awaiting_clock.get(index) {
            if mix >= clock || out.is_full() {
                index = index.saturating_add(1);
                continue;
            }
            // The clock was at `clock` `age` ago, and passed the frame
            // `clock - mix` frames before that.
            let behind =
                std::time::Duration::from_secs_f64(u64_to_f64(clock.saturating_sub(mix)) / rate);
            let _ = out.push(Outbound::Event {
                source,
                event: PlaybackEvent::Heard {
                    utterance,
                    trace_id,
                    ago: age.saturating_add(behind),
                },
                at,
            });
            self.awaiting_clock.swap_remove(index);
            sent = true;
        }
        sent
    }

    /// Forgets every start waiting for the device's clock: the device has
    /// stopped, and its clock starts again from zero.
    pub(crate) fn forget_clock(&mut self) {
        self.awaiting_clock.clear();
    }
}
