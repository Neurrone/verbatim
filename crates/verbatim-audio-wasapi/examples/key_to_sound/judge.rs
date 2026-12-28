//! What a capture says of one key: which sound is its answer, and when that is heard.

use verbatim_audio::MIX;
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR,
};

use super::capture::Packet;

/// How long a stretch of silence must last to end a sound, in 100 ns: 3 ms, so
/// that the quiet between two periods of a voice does not.
const APART: u64 = 30_000;

/// How long after a key the speech it cuts may go on, in 100 ns: 30 ms, for the
/// reader's cut and the periods of sound that Windows had taken by then. What goes on
/// for longer may have run into the answer.
const CUT_WITHIN: u64 = 300_000;

/// How long after a key a sound that begins may still be the speech it cuts, in
/// 100 ns: 20 ms, the period of sound that the engine had taken and the next, which it
/// may take before the cut.
const TAKEN: u64 = 200_000;

/// How much longer than the frames lost before it a packet must take to come, in 100 ns,
/// for the engine to have stopped meanwhile: 50 ms, more than a running one's times
/// stray by.
const STOPPED: u64 = 500_000;

/// Two levels of loudness, each of the loudest there is.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Levels {
    /// What is at least this loud sounds, so that speech goes on until it is not.
    pub(crate) sounds: f32,
    /// An answer is timed from its first frame at least this loud.
    pub(crate) heard: f32,
}

/// The levels for speech. NVDA keeps a sound's faint beginning from 1/1024 up
/// (`nvda/nvdaHelper/local/silenceDetect.h`), and Verbatim skips it up to 1/512
/// (`crates/verbatim-speech/src/trim.rs`). So an answer is timed from a level well
/// above both, or NVDA would be timed from what Verbatim leaves out. Where speech ends
/// is judged by the lower one, so that its faint end is not taken for silence.
pub(crate) const SPEECH: Levels = Levels {
    sounds: 0.001,
    heard: 0.01,
};

/// A stretch that sounds, by the performance counter in 100 ns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Stretch {
    /// Its first frame that sounds, and its last.
    pub(crate) from: u64,
    pub(crate) to: u64,
    /// Its first that is loud enough to be heard.
    pub(crate) heard: Option<u64>,
}

/// A time of which the capture does not say what played.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Hole {
    from: u64,
    /// `None` until something is known again.
    to: Option<u64>,
}

/// What came of a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Heard {
    /// Its answer was heard then.
    At(u64),
    /// Nothing has yet.
    Nothing,
    /// What played as it was pressed goes on, or runs into the answer, so nothing
    /// says where that begins.
    NotApart,
    /// The capture has a hole between the key and the first answer it holds.
    NotTimed,
}

/// What a capture holds, in the order it was played.
pub(crate) struct Captured {
    levels: Levels,
    pub(crate) stretches: Vec<Stretch>,
    holes: Vec<Hole>,
    pub(crate) packets: usize,
    /// Packets whose time Windows said was wrong.
    pub(crate) untimed: usize,
    /// Frames Windows says it did not give, by the packets' positions, but for those of
    /// `starts`.
    pub(crate) lost: u64,
    /// How often the engine started again after it had stopped, as it does with no
    /// stream to play, and gave no packet meanwhile. It then counts a period or two that
    /// it does not give, but they come before the first frame of the stream that started
    /// it: `known` hears every frame of that. So they are no hole.
    pub(crate) starts: usize,
    /// Frames loud enough to be heard.
    pub(crate) loud: usize,
    /// The position that the next packet begins at, if none is lost.
    next: Option<u64>,
    /// When the packet before ended, if its time is known.
    ended: Option<u64>,
    /// When the last packet whose time is known ended.
    known: u64,
}

impl Captured {
    pub(crate) fn new(levels: Levels) -> Self {
        Self {
            levels,
            stretches: Vec::new(),
            holes: Vec::new(),
            packets: 0,
            untimed: 0,
            lost: 0,
            starts: 0,
            loud: 0,
            next: None,
            ended: None,
            known: 0,
        }
    }

    /// Takes the next packet, which holds `samples`.
    pub(crate) fn packet(&mut self, packet: &Packet, samples: &[f32]) {
        let lasting = |frames: u64| frames * 10_000_000 / u64::from(MIX.sample_rate.get());
        let after =
            |frames: usize| packet.at + lasting(u64::try_from(frames).expect("a packet's frames"));
        let flagged = |flag: i32| packet.flags & flag.cast_unsigned() != 0;
        let untimed = flagged(AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0);
        let expected = self.next.unwrap_or(packet.position);
        let lost = packet.position.saturating_sub(expected);
        self.next = Some(packet.position + u64::from(packet.frames));
        self.packets += 1;
        let ended = self.ended.take();
        let stopped =
            !untimed && ended.is_some_and(|ended| packet.at >= ended + lasting(lost) + STOPPED);
        if stopped {
            self.starts += 1;
        } else if lost > 0 {
            self.lost += lost;
            self.unknown_from(self.known);
        }
        // What the packet holds is not to be read then.
        let silent = flagged(AUDCLNT_BUFFERFLAGS_SILENT.0);
        if untimed {
            self.untimed += 1;
            if !silent && samples.iter().any(|sample| *sample != 0.0) {
                self.unknown_from(self.known);
            }
            return;
        }
        self.known_from(packet.at);
        if !silent {
            for (index, sample) in samples.iter().enumerate() {
                self.frame(after(index), *sample);
            }
        }
        self.known = after(samples.len());
        self.ended = Some(self.known);
    }

    /// Takes the frame played at `at`.
    fn frame(&mut self, at: u64, sample: f32) {
        if sample.abs() < self.levels.sounds {
            return;
        }
        let heard = (sample.abs() >= self.levels.heard).then_some(at);
        self.loud += usize::from(heard.is_some());
        match self.stretches.last_mut() {
            Some(last) if at.saturating_sub(last.to) < APART => {
                last.to = at.max(last.to);
                last.heard = last.heard.or(heard);
            }
            _ => self.stretches.push(Stretch {
                from: at,
                to: at,
                heard,
            }),
        }
    }

    /// The stretches that sounded from `pressed` until `next`, the one that a key at
    /// `pressed` found playing too.
    pub(crate) fn since(&self, pressed: u64, next: u64) -> impl Iterator<Item = &Stretch> {
        self.stretches
            .iter()
            .skip_while(move |each| each.to < pressed)
            .take_while(move |each| each.from < next)
    }

    /// Nothing says what played from `from` until the next [`Captured::known_from`].
    fn unknown_from(&mut self, from: u64) {
        if self.holes.last().is_none_or(|last| last.to.is_some()) {
            self.holes.push(Hole { from, to: None });
        }
    }

    /// What plays from `at` is known.
    fn known_from(&mut self, at: u64) {
        if let Some(last) = self.holes.last_mut() {
            last.to.get_or_insert(at);
        }
    }

    /// When the answer to a key pressed at `pressed` was heard, and whether the capture
    /// can say so. What it says other than [`Heard::Nothing`] does not change as more
    /// is captured, except that what goes on is [`Heard::Nothing`] until it has gone
    /// on for too long.
    pub(crate) fn heard(&self, pressed: u64, cuts: bool) -> Heard {
        let answer = self.answer(pressed, cuts);
        let until = match answer {
            Heard::At(at) => at,
            Heard::Nothing => u64::MAX,
            Heard::NotApart | Heard::NotTimed => return answer,
        };
        let hole = self
            .holes
            .iter()
            .any(|hole| hole.from <= until && hole.to.is_none_or(|to| to >= pressed));
        if hole { Heard::NotTimed } else { answer }
    }

    /// The same, of what was captured, whatever holes there are. With nothing playing at
    /// the key, it is the first sound since. Where the key `cuts` speech, that speech goes
    /// on for at most [`CUT_WITHIN`], and what else sounds only within [`TAKEN`] of the
    /// key is still that voice after a silence of its own. The first sound after both
    /// answers. One heard within [`TAKEN`] that goes on past it may be either.
    ///
    /// No length of a silence is weighed, since an answer has silences too. So a voice
    /// that a reader cuts later than [`TAKEN`], and that was silent just then, is taken
    /// for the answer.
    pub(crate) fn answer(&self, pressed: u64, cuts: bool) -> Heard {
        let mut since = self
            .stretches
            .iter()
            .skip_while(|each| each.to < pressed)
            .peekable();
        if let Some(playing) = since.next_if(|each| each.from < pressed)
            && (!cuts || playing.to > pressed + CUT_WITHIN)
        {
            return Heard::NotApart;
        }
        let taken = if cuts { pressed + TAKEN } else { pressed };
        match since
            .filter(|each| each.to >= taken)
            .find_map(|each| each.heard)
        {
            None => Heard::Nothing,
            Some(at) if at < taken => Heard::NotApart,
            Some(at) => Heard::At(at),
        }
    }
}

/// The value of `sorted` that `percent` of them do not pass.
pub(crate) fn percentile(sorted: &[f64], percent: usize) -> f64 {
    sorted[(sorted.len() * percent).div_ceil(100).max(1) - 1]
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 10_000;

    /// A capture that is loud from each first time to each second, in ms.
    fn loud(of: &[(u64, u64)]) -> Captured {
        let mut all = Captured::new(SPEECH);
        for &(from, to) in of {
            for at in from..=to {
                all.frame(at * MS, 0.1);
            }
        }
        all
    }

    /// What `of` says of a key that cuts at 1,000 ms.
    fn after_a_cut(of: &[(u64, u64)]) -> Heard {
        loud(of).heard(1_000 * MS, true)
    }

    #[test]
    fn frames_a_voices_period_apart_are_one_stretch() {
        let all = loud(&[(0, 0), (2, 2), (4, 4), (9, 9), (10, 10)]);
        let stretch = |from: u64, to: u64| Stretch {
            from: from * MS,
            to: to * MS,
            heard: Some(from * MS),
        };
        assert_eq!(all.stretches, [stretch(0, 4), stretch(9, 10)]);
    }

    #[test]
    fn a_silent_reader_has_no_answer() {
        assert_eq!(loud(&[]).heard(5 * MS, false), Heard::Nothing);
        let all = loud(&[(0, 900)]);
        assert_eq!(all.heard(2_000 * MS, false), Heard::Nothing);
        // The key cut what played, and nothing came after it.
        assert_eq!(after_a_cut(&[(0, 1_010)]), Heard::Nothing);
    }

    #[test]
    fn a_keys_stretches_are_those_until_the_next_key() {
        let all = loud(&[(0, 90), (100, 210), (220, 300), (320, 400)]);
        let begin = |from: u64, next: u64| -> Vec<u64> {
            let since = all.since(from * MS, next * MS);
            since.map(|each| each.from / MS).collect()
        };
        assert_eq!(begin(200, 310), [100, 220]);
        assert_eq!(begin(310, 500), [320]);
        assert_eq!(begin(410, 500), [0; 0]);
    }

    #[test]
    fn with_nothing_playing_the_first_sound_answers() {
        let all = loud(&[(0, 900), (2_050, 2_060), (2_100, 2_400)]);
        assert_eq!(all.heard(2_000 * MS, false), Heard::At(2_050 * MS));
        // What went on is not taken for one.
        assert_eq!(all.heard(800 * MS, false), Heard::NotApart);
    }

    #[test]
    fn what_a_key_cuts_is_not_its_answer() {
        let answer = Heard::At(1_045 * MS);
        // Cut as it sounds, and later than the period that Windows had taken.
        assert_eq!(after_a_cut(&[(0, 1_012), (1_045, 1_300)]), answer);
        assert_eq!(after_a_cut(&[(0, 1_025), (1_045, 1_300)]), answer);
        // Pressed in a silence of the voice, which sounds once more before the cut.
        let all = [(0, 980), (1_005, 1_012), (1_045, 1_300)];
        assert_eq!(after_a_cut(&all), answer);
        // The same, with no more of it.
        assert_eq!(after_a_cut(&[(0, 980), (1_045, 1_300)]), answer);
        // The voice sounds again at once, and runs into the answer.
        let all = [(0, 980), (1_006, 1_039), (1_080, 1_300)];
        assert_eq!(after_a_cut(&all), Heard::NotApart);
        // Speech that goes on is no answer.
        assert_eq!(after_a_cut(&[(0, 1_400)]), Heard::NotApart);
    }

    #[test]
    fn how_long_a_silence_lasts_does_not_say_which_sound_answers() {
        // The voice falls silent for longer than there is before the answer.
        let all = [(0, 1_002), (1_014, 1_018), (1_028, 1_300)];
        assert_eq!(after_a_cut(&all), Heard::At(1_028 * MS));
        // The answer has a longer silence than there is before it.
        let all = [(0, 1_012), (1_022, 1_024), (1_036, 1_300)];
        assert_eq!(after_a_cut(&all), Heard::At(1_022 * MS));
        // The voice or an early answer.
        let all = [(0, 990), (1_018, 1_021), (1_040, 1_300)];
        assert_eq!(after_a_cut(&all), Heard::NotApart);
    }

    #[test]
    fn an_answer_is_timed_from_what_neither_reader_trims() {
        // NVDA keeps what Verbatim skips: 49 of 32,768.
        let mut all = loud(&[(0, 900)]);
        for at in 2_022..2_032 {
            all.frame(at * MS, 0.0015);
        }
        for at in 2_032..2_100 {
            all.frame(at * MS, -0.1);
        }
        assert_eq!(all.heard(2_000 * MS, false), Heard::At(2_032 * MS));
        // Speech that fades is still going on.
        let mut all = loud(&[(0, 990)]);
        for at in 990..1_035 {
            all.frame(at * MS, 0.0015);
        }
        assert_eq!(all.heard(1_000 * MS, true), Heard::NotApart);
    }

    #[test]
    fn an_answer_after_a_hole_is_not_timed() {
        let mut all = loud(&[(0, 900)]);
        all.unknown_from(2_020 * MS);
        // The answer may be in it.
        assert_eq!(all.heard(2_000 * MS, false), Heard::NotTimed);
        all.known_from(2_030 * MS);
        all.frame(2_030 * MS, 0.1);
        assert_eq!(all.heard(2_000 * MS, false), Heard::NotTimed);
        // It is known all the same to play.
        assert_eq!(all.answer(2_000 * MS, false), Heard::At(2_030 * MS));
        // A hole before the key or after the answer is nothing to it.
        all.frame(3_050 * MS, 0.1);
        all.unknown_from(3_060 * MS);
        assert_eq!(all.heard(3_000 * MS, false), Heard::At(3_050 * MS));
    }

    #[test]
    fn a_packet_that_cannot_be_timed_is_a_hole_unless_it_is_silent() {
        const TIME_WRONG: u32 = 4;
        const SILENT: u32 = 2;
        // Packets of 10 ms from 0 ms, the key at 5 ms: each one's flags and what it
        // holds, and how many frames are lost before the last.
        let heard = |of: &[(u32, f32)], lost: u64| {
            let mut all = Captured::new(SPEECH);
            for (index, &(flags, sample)) in (0_u64..).zip(of) {
                let last = usize::try_from(index).unwrap() + 1 == of.len();
                let packet = Packet {
                    begins: 0,
                    frames: 480,
                    flags,
                    position: index * 480 + if last { lost } else { 0 },
                    at: index * 10 * MS,
                };
                all.packet(&packet, &[sample; 480]);
            }
            all.heard(5 * MS, false)
        };
        let answer = Heard::At(20 * MS);
        assert_eq!(heard(&[(0, 0.0), (0, 0.0), (0, 0.1)], 0), answer);
        // It begins in the packet with a wrong time.
        let wrong = (TIME_WRONG, 0.1);
        assert_eq!(heard(&[(0, 0.0), wrong, (0, 0.1)], 0), Heard::NotTimed);
        let wrong = (TIME_WRONG, 0.0);
        assert_eq!(heard(&[(0, 0.0), wrong, (0, 0.1)], 0), answer);
        // It begins after lost frames.
        let all = [(0, 0.0), (0, 0.0), (0, 0.1)];
        assert_eq!(heard(&all, 480), Heard::NotTimed);
        // What a silent packet holds is no sound.
        assert_eq!(heard(&[(0, 0.0), (SILENT, 0.1), (0, 0.1)], 0), answer);
    }

    #[test]
    fn frames_not_given_as_a_stopped_engine_starts_are_no_hole() {
        const TIME_WRONG: u32 = 4;
        // A silent packet from 0 ms, the key at 100 ms, then the answer in a packet that
        // comes at `at` ms, with 960 frames lost before it.
        let after = |first: u32, second: u32, at: u64| {
            let mut all = Captured::new(SPEECH);
            for (flags, position, at, sample) in [(first, 0, 0, 0.0), (second, 1_440, at, 0.1)] {
                let packet = Packet {
                    begins: 0,
                    frames: 480,
                    flags,
                    position,
                    at: at * MS,
                };
                all.packet(&packet, &[sample; 480]);
            }
            (all.heard(20 * MS, false), all.starts, all.lost)
        };
        // Nothing else came for a second.
        assert_eq!(after(0, 0, 1_000), (Heard::At(1_000 * MS), 1, 0));
        // An engine that ran on, by the packets' times, or may have.
        assert_eq!(after(0, 0, 30), (Heard::NotTimed, 0, 960));
        assert_eq!(after(0, 0, 79), (Heard::NotTimed, 0, 960));
        assert_eq!(after(TIME_WRONG, 0, 1_000), (Heard::NotTimed, 0, 960));
        assert_eq!(after(0, TIME_WRONG, 1_000), (Heard::NotTimed, 0, 960));
    }

    #[test]
    fn a_percentile_is_one_of_the_values() {
        let all: Vec<f64> = (1..=20).map(f64::from).collect();
        assert_eq!(percentile(&all, 50).to_string(), "10");
        assert_eq!(percentile(&all, 95).to_string(), "19");
        assert_eq!(percentile(&all[..1], 50).to_string(), "1");
    }
}
