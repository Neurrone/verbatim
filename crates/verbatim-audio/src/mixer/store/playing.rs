//! What the device has played of a source: its events told, its parts and
//! sounds ended and their frames released.

use std::time::{Duration, Instant};

use rtrb::Producer;

use super::parts::Reached;
use super::{Behind, Holds, Kind, Owner, SourceState, Tracked, Voice, VoiceState, voice_len};
use crate::mixer::part_lane::OutputGeneration;
use crate::mixer::records::{Outbound, SoundEnd};
use crate::numbers::u64_to_f64;

/// Where the device's clock was, as a mix position, and when, at `rate` frames a
/// second.
#[derive(Clone, Copy)]
pub(crate) struct ClockAt {
    pub(crate) mix: u64,
    pub(crate) at: Instant,
    pub(crate) rate: f64,
}

/// The device's clock in one pass, which reads it at most once, as the first start
/// asks for it.
pub(crate) enum PassClock<'a> {
    /// The device has none.
    Absent,
    /// None has asked. The reading is none where the device plays nothing.
    Unread(&'a mut dyn FnMut() -> Option<ClockAt>),
    Read(Option<ClockAt>),
}

/// Whether the device's clock has passed a frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Passing {
    NotYet,
    /// At this time; none where it could not be placed on the run's clock. It is no
    /// later than this: a clock that stands, its device having run dry, does not
    /// tell since when.
    Passed(Option<Instant>),
}

impl PassClock<'_> {
    /// Whether it has passed the frame at mix position `mix`.
    fn passing(&mut self, mix: u64) -> Passing {
        let read = match self {
            Self::Absent => None,
            Self::Unread(read) => {
                let read = read();
                *self = Self::Read(read);
                read
            }
            Self::Read(read) => *read,
        };
        let Some(clock) = read.filter(|clock| mix < clock.mix) else {
            return Passing::NotYet;
        };
        let since = u64_to_f64(clock.mix.saturating_sub(mix)) / clock.rate;
        Passing::Passed(clock.at.checked_sub(Duration::from_secs_f64(since)))
    }
}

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

    /// The sounds of `part` that have not ended.
    fn sounds_of(&self, part: OutputGeneration) -> impl Iterator<Item = &Voice> {
        let voices = self.voices.iter();
        voices.filter(move |voice| voice.owner == Owner::Part(part))
    }

    /// Whether the first frame of `tracked` has played: of its audio, or of its
    /// sounds, which start together, where it has none.
    pub(super) fn has_begun(&self, tracked: &Tracked, played: u64) -> bool {
        match tracked.holds {
            Holds::Nothing => false,
            Holds::Audio => self.frame_played(tracked.start, played),
            Holds::Sounds => self.sounds_of(tracked.part).all(|voice| match voice.state {
                VoiceState::Waiting => false,
                VoiceState::Playing { start } => start < played,
                VoiceState::Resume { .. } | VoiceState::Retired => true,
            }),
        }
    }

    /// Whether what of `part` stands before the place `position`, as `behind`
    /// says, has played: every frame before it, and, in a part with no audio of
    /// its own, its sounds. They are waited for no longer than until a later part
    /// has begun, since that is mixed over them. The sounds of a part with audio
    /// are not waited for: they play on over what follows.
    pub(super) fn is_over(
        &self,
        (part, position): (OutputGeneration, u64),
        behind: Behind,
        played: u64,
    ) -> bool {
        if !self.played_up_to(position, played) {
            return false;
        }
        let mut later = self.tracked.iter();
        let own = later.find(|tracked| tracked.part == part);
        let waits = own.is_some_and(|own| own.holds == Holds::Sounds);
        if behind == Behind::Frames || !waits {
            return true;
        }
        let channels = self.channels;
        let ended = |voice: &Voice| match voice.state {
            VoiceState::Waiting | VoiceState::Resume { .. } => false,
            VoiceState::Playing { start } => {
                start.saturating_add(voice_len(voice, channels)) <= played
            }
            VoiceState::Retired => true,
        };
        self.sounds_of(part).all(ended) || later.any(|later| self.has_begun(later, played))
    }

    /// The mix position of the first frame of `part`, whose place in the source is
    /// `position`, where the device still has what tells it.
    fn begins_at(&self, part: OutputGeneration, position: u64) -> Option<u64> {
        let sound = |voice: &Voice| match voice.state {
            VoiceState::Playing { start } => Some(start),
            VoiceState::Waiting | VoiceState::Resume { .. } | VoiceState::Retired => None,
        };
        let audio = self.mix_position(position);
        audio.or_else(|| self.sounds_of(part).find_map(sound))
    }

    /// Reports every event whose moment has played, retires the voices that have
    /// played to their end and reports each sound that ended, while the ring has
    /// room, then lets go of the frames that
    /// have played. `played` is how far the open stream has: with none open,
    /// nothing is reached, however little stands before it, and only what
    /// ended is reported. A start waits for the device's clock where it has one.
    /// It is told at `at`, the pass's time, or at the time the clock passed its
    /// frame if that was before: a pass that comes late learns of both at once, and
    /// the device took the frame before it was heard. Returns whether it sent
    /// anything.
    pub(crate) fn fire(
        &mut self,
        source: usize,
        played: Option<u64>,
        clock: &mut PassClock<'_>,
        at: Instant,
        out: &mut Producer<Outbound>,
    ) -> bool {
        let clocked = !matches!(clock, PassClock::Absent);
        let mut sent = self.tell_dropped(source, out);
        while let Some(pending) = self.events.front() {
            let due = match pending.kind {
                Kind::Start => played.is_some_and(|played| {
                    let mut tracked = self.tracked.iter();
                    let part = tracked.find(|tracked| tracked.part == pending.part);
                    part.is_some_and(|part| self.has_begun(part, played))
                }),
                Kind::Mark(_, behind) | Kind::End(behind) => played.is_some_and(|played| {
                    self.is_over((pending.part, pending.position), behind, played)
                }),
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
                    let mix = self.begins_at(part, pending.position).filter(|_| {
                        clocked && self.awaiting_clock.len() < self.awaiting_clock.capacity()
                    });
                    let mut taken = at;
                    if let Some(mix) = mix {
                        if let Passing::Passed(Some(heard)) = clock.passing(mix) {
                            taken = taken.min(heard);
                        }
                        self.awaiting_clock.push((part, mix, taken));
                    }
                    let clocked = mix.is_some();
                    Reached::Started { clocked }.of(part, taken)
                }
                Kind::Mark(mark, _) => Reached::Mark(mark).of(part, at),
                Kind::End(_) => {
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
        // Only now, since a start is told by where its sound was mixed.
        if let Some(played) = played {
            self.release_voices(played);
        }
        while !out.is_full()
            && let Some((sound, how)) = self.ended.pop_front()
        {
            let _ = out.push(Outbound::Ended { source, sound, how });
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

    /// Reports, while the ring has room, each start the device's `clock` has
    /// passed, and when: no earlier than its start was told at, which a reading
    /// older than its pass would otherwise allow. Returns whether it sent any.
    pub(crate) fn heard_by_clock(
        &mut self,
        source: usize,
        clock: &mut PassClock<'_>,
        out: &mut Producer<Outbound>,
    ) -> bool {
        let mut sent = false;
        let mut index = 0;
        while let Some(&(generation, mix, taken)) = self.awaiting_clock.get(index) {
            if out.is_full() {
                break;
            }
            let Passing::Passed(at) = clock.passing(mix) else {
                index = index.saturating_add(1);
                continue;
            };
            let at = at.map(|heard| heard.max(taken));
            let played = crate::Played::Heard { generation, at };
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

    /// What is told of a part of 20 frames, at one a millisecond, by a pass at the
    /// time given and one after it, each with the clock's reading: how far it was
    /// and how long after the first pass, before it where negative.
    fn told_with_clock(first: (u64, i64), second: (u64, i64)) -> (Instant, Vec<Played>) {
        let format = PcmFormat::parse(1_000, 1).unwrap();
        let mut store = SourceState::new(true, format);
        let (mut out, mut ring) = RingBuffer::new(8);
        let generation = OutputGeneration(1);
        let (block, _) = Block::fill(&[0.5; 20], Framing::of(1).unwrap());
        store.register(generation);
        store.frames(generation, &block);
        store.mix_into(20, 0, &mut [0.0; 20]);
        let at = Instant::now();
        for (mix, ms) in [first, second] {
            let mut read = || {
                Some(ClockAt {
                    mix,
                    at: after(at, ms),
                    rate: 1_000.0,
                })
            };
            let clock = &mut PassClock::Unread(&mut read);
            store.fire(0, Some(1), clock, at, &mut out);
            store.heard_by_clock(0, clock, &mut out);
        }
        let mut told = Vec::new();
        while let Ok(Outbound::Played { played, .. }) = ring.pop() {
            told.push(played);
        }
        (at, told)
    }

    fn after(at: Instant, ms: i64) -> Instant {
        let by = Duration::from_millis(ms.unsigned_abs());
        if ms < 0 {
            at.checked_sub(by).unwrap()
        } else {
            at + by
        }
    }

    fn told(started: Instant, heard: Instant) -> [Played; 2] {
        let generation = OutputGeneration(1);
        let clocked = true;
        let started = Played::Started {
            generation,
            at: started,
            clocked,
        };
        let at = Some(heard);
        [started, Played::Heard { generation, at }]
    }

    /// A start is told as heard at the time the device's clock passed it: three
    /// frames past it, at one a millisecond, read ten milliseconds after the pass
    /// that saw it start, is seven after that pass.
    #[test]
    fn a_start_is_heard_when_the_devices_clock_passed_its_first_frame() {
        let (at, was) = told_with_clock((0, 0), (3, 10));
        assert_eq!(was, told(at, after(at, 7)));
    }

    /// A pass that comes only once the clock has passed the first frame tells the
    /// start no later than it was heard.
    #[test]
    fn a_start_learned_late_is_no_later_than_it_was_heard() {
        let (at, was) = told_with_clock((10, 0), (10, 5));
        assert_eq!(was, told(after(at, -10), after(at, -10)));
    }

    /// A clock's reading older than its pass, which had not passed the first frame,
    /// does not let a later one tell it as heard before its start was told.
    #[test]
    fn a_start_is_heard_no_earlier_than_it_was_told() {
        let (at, was) = told_with_clock((0, -5), (14, 9));
        assert_eq!(was, told(at, at));
    }

    /// A sound waits for room for the start it may add, as audio does.
    #[test]
    fn a_sound_is_taken_only_with_room_for_its_start() {
        let mut store = SourceState::new(true, PcmFormat::parse(1_000, 1).unwrap());
        let generation = OutputGeneration(1);
        store.register(generation);
        assert!(store.admits_sound());
        while store.admits_event() {
            store.mark(generation, verbatim_model::SpeechMark(0));
        }
        assert!(!store.admits_sound());
    }
}
