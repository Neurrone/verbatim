//! What the device has played of a source: its events told, its parts and
//! sounds ended and their frames released.

use std::time::Instant;

use rtrb::Producer;

use super::parts::Reached;
use super::{Kind, SourceState, VoiceState, voice_len};
use crate::mixer::records::{Outbound, SoundEnd};
use crate::numbers::u64_to_f64;

impl SourceState {
    /// The index in `data` of the first sample of source position
    /// `position`.
    pub(super) fn sample_index(&self, position: u64) -> usize {
        usize::try_from(position.saturating_sub(self.data_start))
            .unwrap_or(usize::MAX)
            .saturating_mul(self.channels)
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
            let _ = out.push(Outbound::Sound(voice.frames));
            sent = true;
        }
        sent
    }

    /// Whether nothing is left to tell, and every voice has left.
    pub(crate) fn nothing_left_to_tell(&self) -> bool {
        self.events.is_empty()
            && self.ended.is_empty()
            && self.returned.is_empty()
            && self
                .voices
                .iter()
                .all(|voice| voice.state != VoiceState::Retired)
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

    /// Retires the voices that have played to their end, then reports each
    /// sound that ended and every event whose moment
    /// has played, while the ring has room, then lets go of the frames that
    /// have played. `played` is how far the open stream has: with none open,
    /// nothing is reached, however little stands before it, and only what
    /// ended is reported. A start waits for the device's clock when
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
        let mut sent = self.tell_dropped(source, out);
        while !out.is_full()
            && let Some((sound, how)) = self.ended.pop_front()
        {
            let _ = out.push(Outbound::Ended { source, sound, how });
            sent = true;
        }
        while let Some(pending) = self.events.front() {
            let due = match pending.kind {
                Kind::Start => {
                    played.is_some_and(|played| self.frame_played(pending.position, played))
                }
                Kind::Mark(_) | Kind::End => {
                    played.is_some_and(|played| self.played_up_to(pending.position, played))
                }
                Kind::Room(_) => {
                    let reached = |played| self.played_up_to(pending.position, played);
                    played.is_some_and(reached) || !self.tracks(pending.part)
                }
            };
            if !due || out.is_full() {
                break;
            }
            let Some(pending) = self.events.pop_front() else {
                break;
            };
            let part = pending.part;
            let told = match pending.kind {
                Kind::Start => {
                    let mix = self.mix_position(pending.position).filter(|_| {
                        clocked && self.awaiting_clock.len() < self.awaiting_clock.capacity()
                    });
                    if let Some(mix) = mix {
                        self.awaiting_clock.push((part, mix));
                    }
                    let clocked = mix.is_some();
                    Reached::Started { clocked }.of(part, at)
                }
                Kind::Mark(mark) => Reached::Mark(mark).of(part, at),
                Kind::End => {
                    self.tracked.retain(|tracked| tracked.part != part);
                    Reached::Finished.of(part, at)
                }
                Kind::Room(room) => crate::Played::Room(room),
            };
            let _ = out.push(Outbound::Played {
                source,
                played: told,
            });
            sent = true;
        }
        if let Some(played) = played {
            self.release_frames(played);
        }
        sent
    }

    /// Retires voices that have played to their end.
    fn release_voices(&mut self, played: u64) {
        let channels = self.channels;
        for voice in &mut self.voices {
            if let VoiceState::Playing { start } = voice.state
                && start.saturating_add(voice_len(voice, channels)) <= played
            {
                voice.retire(SoundEnd::Completed, &mut self.ended);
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
            if segment.len > 0 {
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
            if let VoiceState::Playing { start } = voice.state {
                let len = voice_len(voice, channels);
                if start >= played {
                    voice.state = VoiceState::Waiting;
                } else {
                    let heard = played.saturating_sub(start);
                    if heard >= len {
                        voice.retire(SoundEnd::Completed, &mut self.ended);
                    } else {
                        voice.state = VoiceState::Resume { heard };
                    }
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
        while let Some(&(part, mix)) = self.awaiting_clock.get(index) {
            if mix >= clock || out.is_full() {
                index = index.saturating_add(1);
                continue;
            }
            // The clock was at `clock` `age` ago, and passed the frame
            // `clock - mix` frames before that.
            let behind =
                std::time::Duration::from_secs_f64(u64_to_f64(clock.saturating_sub(mix)) / rate);
            let played = Reached::Heard(age.saturating_add(behind)).of(part, at);
            let _ = out.push(Outbound::Played { source, played });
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

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use rtrb::RingBuffer;

    use super::*;
    use crate::mixer::part_lane::OutputGeneration;
    use crate::mixer::records::{Block, Framing};
    use crate::{PcmFormat, Played};

    /// A start is told as heard at the time the device's clock passed it: three
    /// frames past it, at one a millisecond, read two milliseconds before the
    /// pass, is five before the pass.
    #[test]
    fn a_start_is_heard_when_the_devices_clock_passed_its_first_frame() {
        let format = PcmFormat::parse(1_000, 1).unwrap();
        let mut store = SourceState::new(true, format);
        let (mut out, mut ring) = RingBuffer::new(8);
        let generation = OutputGeneration(1);
        let (block, _) = Block::fill(&[0.5; 20], Framing::of(1).unwrap());
        store.register(generation);
        store.frames(generation, &block);
        store.mix_into(20, 0, &mut [0.0; 20]);
        let at = Instant::now();
        store.fire(0, Some(1), true, at, &mut out);
        let mut heard = |clock| {
            store.heard_by_clock(0, clock, 1_000.0, Duration::from_millis(2), at, &mut out);
        };
        heard(0);
        heard(3);
        let mut told = Vec::new();
        while let Ok(Outbound::Played { played, .. }) = ring.pop() {
            told.push(played);
        }
        let clocked = true;
        let started = Played::Started {
            generation,
            at,
            clocked,
        };
        let at = at.checked_sub(Duration::from_millis(5));
        assert_eq!(told, [started, Played::Heard { generation, at }]);
    }
}
