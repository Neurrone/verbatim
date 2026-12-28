//! What a capture says of one key: which sound is its answer, and when that began.

/// How long a stretch of silence must last to end a sound, in 100 ns: 3 ms, so
/// that the quiet between two periods of a voice does not.
const APART: u64 = 30_000;

/// How long after a key the speech it cuts may still sound, in 100 ns: 30 ms, for
/// the reader's cut and the period Windows had taken.
const CUT_WITHIN: u64 = 300_000;

/// How long after a key a sound may still be the speech it cuts, in 100 ns: 20 ms,
/// the period of sound that the engine had taken and the next, which it may take
/// before the cut. An answer that begins sooner is not told apart from it.
const TAKEN: u64 = 200_000;

/// A stretch that sounds, by the performance counter in 100 ns: from its first
/// frame above the silence level until its last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Stretch {
    pub(crate) from: u64,
    pub(crate) to: u64,
}

/// Adds a frame that sounds, heard at `at`, to `stretches`.
pub(crate) fn add(stretches: &mut Vec<Stretch>, at: u64) {
    match stretches.last_mut() {
        Some(last) if at.saturating_sub(last.to) < APART => last.to = at.max(last.to),
        _ => stretches.push(Stretch { from: at, to: at }),
    }
}

/// What came of a key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Heard {
    /// Its answer began then.
    At(u64),
    /// Nothing has yet.
    Nothing,
    /// What played as it was pressed goes on, or runs into the answer, so nothing
    /// says where that begins.
    NotApart,
}

/// When the answer to a key pressed at `pressed` began. With nothing playing, it is
/// the first sound since. Where the key `cuts` speech, it is what comes after the
/// longest silence that began within [`CUT_WITHIN`] of the key: a voice has short
/// silences of its own, one of which may be going on as the key is pressed. What
/// begins within [`TAKEN`] of the key is still that voice.
pub(crate) fn heard(stretches: &[Stretch], pressed: u64, cuts: bool) -> Heard {
    let Some(first) = stretches.iter().position(|each| each.to >= pressed) else {
        return Heard::Nothing;
    };
    let playing = stretches[first].from < pressed;
    if !cuts {
        return if playing {
            Heard::NotApart
        } else {
            Heard::At(stretches[first].from)
        };
    }
    let playing = stretches[first].from < pressed + TAKEN;
    let mut longest = None;
    let mut silent_from = if playing {
        stretches[first].to
    } else {
        pressed
    };
    let mut next = if playing { first + 1 } else { first };
    while silent_from <= pressed + CUT_WITHIN {
        let Some(sound) = stretches.get(next) else {
            // This silence is the longest until something ends it.
            return Heard::Nothing;
        };
        let lasts = sound.from - silent_from;
        if longest.is_none_or(|(most, _)| lasts > most) {
            longest = Some((lasts, sound.from));
        }
        (silent_from, next) = (sound.to, next + 1);
    }
    longest.map_or(Heard::NotApart, |(_, at)| Heard::At(at))
}

/// The value of `sorted` that `percent` of them do not pass.
pub(crate) fn percentile(sorted: &[f64], percent: usize) -> f64 {
    sorted[(sorted.len() * percent).div_ceil(100).max(1) - 1]
}

#[cfg(test)]
mod tests {
    use super::*;

    const MS: u64 = 10_000;

    fn stretches(of: &[(u64, u64)]) -> Vec<Stretch> {
        of.iter()
            .map(|&(from, to)| Stretch {
                from: from * MS,
                to: to * MS,
            })
            .collect()
    }

    #[test]
    fn frames_a_voices_period_apart_are_one_stretch() {
        let mut all = Vec::new();
        for at in [0, 2, 4, 9, 10] {
            add(&mut all, at * MS);
        }
        assert_eq!(all, stretches(&[(0, 4), (9, 10)]));
    }

    #[test]
    fn a_silent_reader_has_no_answer() {
        assert_eq!(heard(&[], 5 * MS, false), Heard::Nothing);
        assert_eq!(
            heard(&stretches(&[(0, 900)]), 2_000 * MS, false),
            Heard::Nothing
        );
        // The key cut what played, and nothing came after it.
        assert_eq!(
            heard(&stretches(&[(0, 1_010)]), 1_000 * MS, true),
            Heard::Nothing
        );
    }

    #[test]
    fn with_nothing_playing_the_first_sound_answers() {
        let all = stretches(&[(0, 900), (2_050, 2_060), (2_100, 2_400)]);
        assert_eq!(heard(&all, 2_000 * MS, false), Heard::At(2_050 * MS));
        // What went on is not taken for one.
        assert_eq!(heard(&all, 800 * MS, false), Heard::NotApart);
    }

    #[test]
    fn what_a_key_cuts_is_not_its_answer() {
        // Cut as it sounds.
        let all = stretches(&[(0, 1_012), (1_045, 1_300)]);
        assert_eq!(heard(&all, 1_000 * MS, true), Heard::At(1_045 * MS));
        // Pressed in a silence of the voice, which sounds once more before the cut.
        let all = stretches(&[(0, 980), (1_005, 1_012), (1_045, 1_300)]);
        assert_eq!(heard(&all, 1_000 * MS, true), Heard::At(1_045 * MS));
        // The same, with no more of it.
        let all = stretches(&[(0, 980), (1_045, 1_300)]);
        assert_eq!(heard(&all, 1_000 * MS, true), Heard::At(1_045 * MS));
        // The voice sounds again at once, and runs into the answer.
        let all = stretches(&[(0, 980), (1_006, 1_039), (1_080, 1_300)]);
        assert_eq!(heard(&all, 1_000 * MS, true), Heard::NotApart);
        // Speech that goes on is no answer.
        let all = stretches(&[(0, 1_400)]);
        assert_eq!(heard(&all, 1_000 * MS, true), Heard::NotApart);
    }

    #[test]
    fn a_percentile_is_one_of_the_values() {
        let all: Vec<f64> = (1..=20).map(f64::from).collect();
        assert_eq!(percentile(&all, 50).to_string(), "10");
        assert_eq!(percentile(&all, 95).to_string(), "19");
        assert_eq!(percentile(&all[..1], 50).to_string(), "1");
    }
}
