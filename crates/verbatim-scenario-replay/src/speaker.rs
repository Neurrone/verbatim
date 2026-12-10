//! The speech process: what Verbatim's speech says in words, and how much of
//! it is heard.
//!
//! An utterance lasts as long as NVDA's speech with its words took in the
//! recording, and one the recording has no length for is a miss, with no rate
//! to guess one by (Dickson, 2026-12-06).

use std::collections::{BTreeMap, VecDeque};
use std::fmt;

use verbatim_core_rewrite::SpeechProgress;
use verbatim_model::peer::Time;
use verbatim_model::{
    KeySeq, SpeechPriority, Theme, ThemeOptions, TraceId, Utterance, UtteranceId, UtteranceSegment,
};
use verbatim_speech::{ActiveTheme, SpeechItem, ThemeHandle, ThemePresenter};
use verbatim_world::SimTime;
use verbatim_world::format::{Of, Say, Speech};

/// How long one of NVDA's recorded requests for speech took to be heard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Length {
    /// The utterance that holds its end was heard to it, and the utterances
    /// it became that were heard took this many microseconds in all, each
    /// from when its synthesizer was given it.
    Heard(u64),
    /// The utterance that holds its end was cut off, or never given, as when
    /// NVDA cancelled its speech partway through the request or dropped the
    /// request before any of it was given, so the recording does not tell.
    CutOff,
}

/// NVDA's recorded requests for speech: by their words, each text's lengths
/// in the order NVDA asked for it.
///
/// Verbatim's utterance matches the first request left with exactly its
/// words, any run of white space counting as one space and none at either
/// end, so the second time Verbatim says a text takes the second time NVDA
/// asked for it. A request is matched before NVDA's speech dictionaries and
/// symbol processing reword it, as Verbatim's own text is, and lasts as long
/// as the utterances NVDA's speech manager made of it took, each from when
/// the synthesizer was given it to its end; spelling splits one request into
/// several. One more urgent speech interrupted is given again, and only its
/// giving that was heard counts (Claude, 2026-12-06).
#[derive(Debug, Default)]
pub(crate) struct Recording(BTreeMap<String, VecDeque<Length>>);

impl Recording {
    pub(crate) fn new(says: &[Say], speech: &[Speech]) -> Self {
        let mut recorded = Self::default();
        for say in says {
            let made = speech.iter().filter(|one| match one.of {
                Of::Say(n) | Of::Ends(n) => n == say.n,
                Of::NoSay => false,
            });
            let mut took = 0_u64;
            // The last giving of the utterance that holds its end: none when
            // it was dropped or cut before it.
            let mut ended = None;
            for one in made {
                let heard = one.heard.map(|heard| heard.0.saturating_sub(one.t.0));
                took = took.saturating_add(heard.unwrap_or(0));
                if one.of == Of::Ends(say.n) {
                    ended = Some(heard.is_some());
                }
            }
            let length = match ended {
                Some(true) => Length::Heard(took),
                Some(false) | None => Length::CutOff,
            };
            recorded
                .0
                .entry(words(&say.text))
                .or_default()
                .push_back(length);
        }
        recorded
    }

    /// Takes the next recorded utterance with these words.
    fn take(&mut self, words: &str) -> Lasts {
        let next = self.0.get_mut(words).and_then(VecDeque::pop_front);
        next.map_or(Lasts::Unrecorded, Lasts::Recorded)
    }
}

/// A text as an utterance is matched by: its words, one space between them.
fn words(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// How long an utterance being said lasts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lasts {
    /// As long as NVDA's request with its words.
    Recorded(Length),
    /// The recording has no request with its words left, so it never ends
    /// of itself.
    Unrecorded,
}

/// What Verbatim said that the recording cannot time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SpeechMiss {
    /// Words the recording holds no request of, or none left.
    Unrecorded(String),
    /// Words still being said when the replay ended, past where the recording
    /// cut NVDA's off.
    PastCutOff(String),
}

impl fmt::Display for SpeechMiss {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unrecorded(words) => write!(f, "the recording has no request {words:?} left"),
            Self::PastCutOff(words) => {
                write!(f, "{words:?} goes on past where the recording cut it off")
            }
        }
    }
}

/// An utterance as it is spoken.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Spoken {
    pub(crate) words: String,
    /// Whether it is cancelled at once.
    pub(crate) cut: bool,
    /// Why the recording cannot time it.
    pub(crate) miss: Option<SpeechMiss>,
}

/// Where in its utterance a mark or end is reached: the recording tells when
/// an utterance began and ended, and nothing of the words between.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Point {
    Start,
    End,
}

/// An utterance still to be heard.
#[derive(Debug)]
struct Queued {
    utterance: UtteranceId,
    /// Its words matched.
    words: String,
    lasts: Lasts,
    /// Each mark and its end still to come, in order.
    items: VecDeque<(Point, Coming)>,
}

/// A mark or an utterance's end still to come, which becomes speech's
/// progress at the time it is reached.
#[derive(Debug, Clone, Copy)]
enum Coming {
    /// The mark numbered so.
    Mark(u32),
    /// The utterance's end.
    Ended,
}

/// What is being said, and what waits.
#[derive(Debug)]
struct Speaking {
    /// When the one being said started.
    since: SimTime,
    now: Queued,
    then: VecDeque<Queued>,
}

/// Whether speech is heard or paused, NVDA's `isPaused`
/// (`speech/speech.py` 233 and `pauseSpeech`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Playback {
    Speaking,
    /// Paused at `since`: no utterance's time to be heard runs.
    Paused {
        since: SimTime,
    },
}

#[derive(Debug)]
pub(crate) struct Speaker {
    presenter: ThemePresenter,
    recorded: Recording,
    /// The last key that cancelled speech.
    cancelled: KeySeq,
    speaking: Option<Speaking>,
    playback: Playback,
}

impl Speaker {
    pub(crate) fn new(recorded: Recording) -> Self {
        // With no sound files, every indication is spoken.
        let theme = ActiveTheme::new(Theme::builtin_default(), |_| None, ThemeOptions::default());
        Self {
            presenter: ThemePresenter::new(ThemeHandle::new(theme)),
            recorded,
            cancelled: KeySeq::NONE_YET,
            speaking: None,
            playback: Playback::Speaking,
        }
    }

    /// A key pauses speech or resumes it, as NVDA's `pauseSpeech`: on the
    /// resume, what is being said has the paused time added to its start,
    /// counted from when it started if that was later than the pause.
    pub(crate) fn toggle_pause(&mut self, now: SimTime) {
        self.playback = match self.playback {
            Playback::Speaking => Playback::Paused { since: now },
            Playback::Paused { since } => {
                if let Some(speaking) = &mut self.speaking {
                    let paused = now.0.saturating_sub(since.0.max(speaking.since.0));
                    speaking.since = SimTime(speaking.since.0.saturating_add(paused));
                }
                Playback::Speaking
            }
        };
    }

    /// Takes an utterance. One cut at once is never heard, so takes no
    /// recorded utterance.
    ///
    /// # Errors
    ///
    /// The sound it plays, or a mark between its words, which no replay
    /// supports.
    pub(crate) fn say(
        &mut self,
        now: SimTime,
        utterance: UtteranceId,
        latest_key: KeySeq,
        speech: &[UtteranceSegment],
    ) -> Result<Spoken, String> {
        let says = Utterance {
            trace_id: TraceId::mint(),
            priority: SpeechPriority::Queued,
            segments: speech.to_vec(),
            source: None,
            validity: None,
            say_all: false,
        };
        let cut = latest_key < self.cancelled;
        let mut words = Vec::new();
        let mut items = VecDeque::new();
        // The marks since the last words, which are inside if more follow.
        let mut after = Vec::new();
        let mut said = false;
        for item in self.presenter.flatten(&says, utterance).items {
            match item {
                SpeechItem::Text(text) => {
                    if !text.trim().is_empty() {
                        if let Some(mark) = after.first().filter(|_| said) {
                            return Err(format!("the mark {mark} between words"));
                        }
                        let marks = after.drain(..).map(Coming::Mark);
                        items.extend(marks.map(|mark| (Point::Start, mark)));
                        said = true;
                    }
                    words.push(text);
                }
                SpeechItem::Mark(mark) => {
                    let mark = u32::try_from(mark.0).map_err(|error| error.to_string())?;
                    after.push(mark);
                }
                SpeechItem::Pitch(_) => {}
                SpeechItem::Sound(cue) => return Err(format!("the sound {}", cue.indication)),
            }
        }
        // NVDA's recorder puts a space between all its parts, white space or not.
        let words = words.join(" ").trim().to_owned();
        if cut {
            let miss = None;
            return Ok(Spoken { words, cut, miss });
        }
        let marks = after.into_iter().map(Coming::Mark);
        items.extend(marks.map(|mark| (Point::End, mark)));
        items.push_back((Point::End, Coming::Ended));
        let matched = self::words(&words);
        let lasts = self.recorded.take(&matched);
        let miss = (lasts == Lasts::Unrecorded).then(|| SpeechMiss::Unrecorded(matched.clone()));
        let queued = Queued {
            utterance,
            words: matched,
            lasts,
            items,
        };
        match &mut self.speaking {
            Some(speaking) => speaking.then.push_back(queued),
            // It starts at once after silence.
            None => {
                self.speaking = Some(Speaking {
                    since: now,
                    now: queued,
                    then: VecDeque::new(),
                });
            }
        }
        Ok(Spoken { words, cut, miss })
    }

    /// A key cancels speech. What it ends was all said before it, so has an
    /// older `latest_key`.
    pub(crate) fn cancel(&mut self, key: KeySeq) -> Vec<UtteranceId> {
        self.cancelled = key;
        self.stop_all_speech()
    }

    /// Core cuts all speech, as NVDA's `speech.cancelSpeech` does: what is
    /// held ends now, and what comes after is said.
    pub(crate) fn stop_all_speech(&mut self) -> Vec<UtteranceId> {
        // A cut ends a pause, as `cancelSpeech` sets `isPaused` false
        // (`speech/speech.py` 233).
        self.playback = Playback::Speaking;
        let Some(Speaking { now, then, .. }) = self.speaking.take() else {
            return Vec::new();
        };
        let held = std::iter::once(now).chain(then);
        held.map(|queued| queued.utterance).collect()
    }

    /// Core drops the stale `utterances`: each it still holds is dropped, its marks
    /// and end with it, and what was to follow starts that much sooner. The
    /// ones it held, which end now; an id it no longer holds is ignored.
    pub(crate) fn drop_stale_speech(
        &mut self,
        now: SimTime,
        utterances: &[UtteranceId],
    ) -> Vec<UtteranceId> {
        let Some(speaking) = self.speaking.take() else {
            return Vec::new();
        };
        // What follows a dropped one being said starts now.
        let since = if utterances.contains(&speaking.now.utterance) {
            now
        } else {
            speaking.since
        };
        let mut held = Vec::new();
        let mut kept = VecDeque::new();
        for queued in std::iter::once(speaking.now).chain(speaking.then) {
            if utterances.contains(&queued.utterance) {
                held.push(queued.utterance);
            } else {
                kept.push_back(queued);
            }
        }
        self.speaking = kept.pop_front().map(|first| Speaking {
            since,
            now: first,
            then: kept,
        });
        held
    }

    /// When the next mark or end is reached; none while what is said has no
    /// recorded end, or speech is paused.
    pub(crate) fn next_due(&self) -> Option<SimTime> {
        if let Playback::Paused { .. } = self.playback {
            return None;
        }
        let speaking = self.speaking.as_ref()?;
        let (point, _) = speaking.now.items.front()?;
        match (point, speaking.now.lasts) {
            (Point::Start, _) => Some(speaking.since),
            (Point::End, Lasts::Recorded(Length::Heard(length))) => {
                Some(SimTime(speaking.since.0.saturating_add(length)))
            }
            (Point::End, Lasts::Recorded(Length::CutOff) | Lasts::Unrecorded) => None,
        }
    }

    /// The mark or end that is reached at `now`, when it is due; what follows
    /// an end starts then.
    pub(crate) fn reached(&mut self, now: SimTime) -> Option<SpeechProgress> {
        let speaking = self.speaking.as_mut()?;
        let utterance = speaking.now.utterance;
        let (_, item) = speaking.now.items.pop_front()?;
        let item = match item {
            Coming::Mark(mark) => SpeechProgress::Mark {
                utterance,
                mark,
                reached: Time(now.0),
            },
            Coming::Ended => SpeechProgress::Ended { utterance },
        };
        if speaking.now.items.is_empty() {
            let Speaking { then, .. } = self.speaking.take()?;
            let mut then = then;
            self.speaking = then.pop_front().map(|first| Speaking {
                since: now,
                now: first,
                then,
            });
        }
        Some(item)
    }

    /// Whether anything is still held.
    pub(crate) fn is_speaking(&self) -> bool {
        self.speaking.is_some()
    }

    /// What is being said past where the recording cut NVDA's off, when the
    /// replay ends.
    pub(crate) fn past_cut_off(&self) -> Option<(UtteranceId, SpeechMiss)> {
        let speaking = self.speaking.as_ref()?;
        let now = &speaking.now;
        let past = now.lasts == Lasts::Recorded(Length::CutOff);
        past.then(|| (now.utterance, SpeechMiss::PastCutOff(now.words.clone())))
    }
}

#[cfg(test)]
mod tests {
    use verbatim_model::peer::fixtures::text;
    use verbatim_model::{SegmentContent, SpeechMark, State};
    use verbatim_world::format::WorldTime;

    use super::*;

    const OLD: KeySeq = KeySeq::new(1);
    const KEY: KeySeq = KeySeq::new(2);

    /// An utterance of the request `of`, given at `t` and heard `length`
    /// later, or cut off.
    fn utterance(t: u64, of: Of, text: &str, length: Option<u64>) -> Speech {
        Speech {
            t: WorldTime(t),
            of,
            text: text.to_owned(),
            heard: length.map(|length| WorldTime(t + length)),
        }
    }

    fn request(n: u32, text: &str) -> Say {
        Say {
            t: WorldTime(0),
            n,
            text: text.to_owned(),
        }
    }

    /// A recording of NVDA's requests, each made one utterance of its text,
    /// with how long it took to be heard, or none when it was cut off.
    fn recording(said: &[(&str, Option<u64>)]) -> Recording {
        let numbered = (1..).zip(said);
        let says: Vec<Say> = numbered
            .clone()
            .map(|(n, (text, _))| request(n, text))
            .collect();
        let speech =
            numbered.map(|(n, (text, length))| utterance(1_000, Of::Ends(n), text, *length));
        Recording::new(&says, &speech.collect::<Vec<_>>())
    }

    /// A speaker whose recording says `a b` 120 ms long, as often as it is
    /// said here.
    fn speaker() -> Speaker {
        Speaker::new(recording(&[("a  b  ", Some(120_000)); 4]))
    }

    fn mark(number: u64) -> UtteranceSegment {
        UtteranceSegment::new(SegmentContent::Mark(SpeechMark(number)))
    }

    /// Two letters, with a mark before them and one after.
    fn marked() -> [UtteranceSegment; 4] {
        let [a, b] = ["a", "b"].map(UtteranceSegment::text);
        [mark(1), a, b, mark(2)]
    }

    /// Says it at `now`, and whether it is cut at once.
    fn say(speaker: &mut Speaker, now: u64, utterance: u64, latest_key: KeySeq) -> bool {
        let utterance = UtteranceId(utterance);
        let spoken = speaker.say(SimTime(now), utterance, latest_key, &marked());
        let spoken = spoken.expect("no sound");
        assert_eq!(spoken.words, "a b");
        assert_eq!(spoken.miss, None);
        spoken.cut
    }

    /// All that is reached by `now`, with when.
    fn reached(speaker: &mut Speaker, now: u64) -> Vec<(u64, String)> {
        let reached = std::iter::from_fn(|| {
            let at = speaker.next_due().filter(|at| at.0 <= now)?;
            Some((at.0, text(&speaker.reached(at)?)))
        });
        reached.collect()
    }

    fn at_mark(at: u64, utterance: u64, mark: u32) -> (u64, String) {
        let utterance = UtteranceId(utterance);
        let reached = Time(at);
        (
            at,
            text(&SpeechProgress::Mark {
                utterance,
                mark,
                reached,
            }),
        )
    }

    fn ended(at: u64, utterance: u64) -> (u64, String) {
        let utterance = UtteranceId(utterance);
        (at, text(&SpeechProgress::Ended { utterance }))
    }

    /// The marks and end of an utterance of `a b` that starts at `at`.
    fn whole(at: u64, utterance: u64) -> [(u64, String); 3] {
        let end = at + 120_000;
        let [first, last] = [(at, 1), (end, 2)].map(|(at, mark)| at_mark(at, utterance, mark));
        [first, last, ended(end, utterance)]
    }

    /// A pause holds what is being said: nothing is reached while paused,
    /// and on the resume the rest comes the paused time later, as NVDA's
    /// `pauseSpeech` pauses the synthesizer.
    #[test]
    fn a_pause_delays_the_rest_by_the_time_paused() {
        let mut speaker = speaker();
        say(&mut speaker, 0, 1, OLD);
        assert_eq!(reached(&mut speaker, 10_000), [at_mark(0, 1, 1)]);
        speaker.toggle_pause(SimTime(50_000));
        assert_eq!(reached(&mut speaker, 1_000_000), []);
        speaker.toggle_pause(SimTime(80_000));
        let rest = [at_mark(150_000, 1, 2), ended(150_000, 1)];
        assert_eq!(reached(&mut speaker, 1_000_000), rest);
    }

    /// What is said during a pause waits from when it was said, not from
    /// the pause.
    #[test]
    fn speech_given_while_paused_waits_from_when_it_was_given() {
        let mut speaker = speaker();
        speaker.toggle_pause(SimTime(0));
        say(&mut speaker, 10_000, 1, OLD);
        assert_eq!(reached(&mut speaker, 1_000_000), []);
        speaker.toggle_pause(SimTime(40_000));
        assert_eq!(reached(&mut speaker, 1_000_000), whole(40_000, 1));
    }

    /// A cut ends a pause, as `cancelSpeech` clears NVDA's `isPaused`: what
    /// is said next is heard at once.
    #[test]
    fn a_cut_ends_the_pause() {
        let mut speaker = speaker();
        say(&mut speaker, 0, 1, OLD);
        speaker.toggle_pause(SimTime(10_000));
        assert_eq!(speaker.stop_all_speech(), [UtteranceId(1)]);
        say(&mut speaker, 20_000, 2, OLD);
        assert_eq!(reached(&mut speaker, 1_000_000), whole(20_000, 2));
    }

    #[test]
    fn speech_is_spoken_in_turn_to_its_end() {
        let mut speaker = speaker();
        assert!(!say(&mut speaker, 0, 1, OLD));
        assert!(!say(&mut speaker, 10_000, 2, OLD));
        let expected = [whole(0, 1), whole(120_000, 2)].concat();
        assert_eq!(reached(&mut speaker, 1_000_000), expected);
        assert!(!speaker.is_speaking());
        // It starts at once after silence.
        assert!(!say(&mut speaker, 1_000_000, 3, OLD));
        assert_eq!(speaker.next_due(), Some(SimTime(1_000_000)));
    }

    /// Each time a text is said takes the length of NVDA's next utterance
    /// of its words, white space aside, in the recording's order.
    #[test]
    fn a_text_said_again_lasts_as_long_as_nvdas_next_utterance_of_it() {
        let said = [
            ("a  b  ", Some(50_000)),
            ("other", Some(1)),
            ("a b", Some(70_000)),
        ];
        let mut speaker = Speaker::new(recording(&said));
        say(&mut speaker, 0, 1, OLD);
        say(&mut speaker, 0, 2, OLD);
        let expected = [
            at_mark(0, 1, 1),
            at_mark(50_000, 1, 2),
            ended(50_000, 1),
            at_mark(50_000, 2, 1),
            at_mark(120_000, 2, 2),
            ended(120_000, 2),
        ];
        assert_eq!(reached(&mut speaker, 1_000_000), expected);
    }

    /// A request is matched by its words as NVDA asked for them, before its
    /// symbols were reworded for the synthesizer, and lasts as long as all
    /// the utterances it became; an utterance of no request times nothing.
    #[test]
    fn a_request_lasts_as_long_as_its_utterances_and_is_matched_by_its_own_words() {
        let says = [request(1, "a.txt b"), request(2, "a b")];
        let speech = [
            utterance(0, Of::Say(1), "a dot txt  ", Some(30_000)),
            utterance(40_000, Of::Ends(1), "b  ", Some(20_000)),
            utterance(60_000, Of::NoSay, "", Some(1_000)),
            utterance(70_000, Of::Say(2), "a  ", Some(50_000)),
            utterance(130_000, Of::Ends(2), "b", Some(70_000)),
        ];
        let mut speaker = Speaker::new(Recording::new(&says, &speech));
        let [a, b] = ["a.txt", "b"].map(UtteranceSegment::text);
        let spoken = speaker.say(SimTime(0), UtteranceId(1), OLD, &[a, b]);
        assert_eq!(spoken.expect("no sound").miss, None);
        say(&mut speaker, 0, 2, OLD);
        let expected = [
            ended(50_000, 1),
            at_mark(50_000, 2, 1),
            at_mark(170_000, 2, 2),
            ended(170_000, 2),
        ];
        assert_eq!(reached(&mut speaker, 1_000_000), expected);
        let unseen = [UtteranceSegment::text("a dot txt")];
        let spoken = speaker.say(SimTime(0), UtteranceId(3), OLD, &unseen);
        let miss = SpeechMiss::Unrecorded("a dot txt".to_owned());
        assert_eq!(spoken.expect("no sound").miss, Some(miss));
    }

    /// A request whose end was cut off, that was dropped before the
    /// synthesizer was given any of it, or that NVDA cancelled after some of
    /// it was heard and before its end was given, has no end.
    #[test]
    fn a_request_whose_end_was_never_heard_never_ends_of_itself() {
        let says = [request(1, "a b"), request(2, "a b"), request(3, "a b")];
        let speech = [
            utterance(0, Of::Say(1), "a", Some(30_000)),
            utterance(40_000, Of::Ends(1), "b", None),
            utterance(50_000, Of::Say(3), "a", Some(30_000)),
        ];
        let mut speaker = Speaker::new(Recording::new(&says, &speech));
        let latest_keys = [
            (1, OLD, KEY),
            (2, KEY, KeySeq::new(3)),
            (3, KeySeq::new(3), KeySeq::new(4)),
        ];
        for (utterance, latest_key, key) in latest_keys {
            say(&mut speaker, 0, utterance, latest_key);
            assert_eq!(
                reached(&mut speaker, 10_000_000),
                [at_mark(0, utterance, 1)]
            );
            let miss = SpeechMiss::PastCutOff("a b".to_owned());
            assert_eq!(speaker.past_cut_off(), Some((UtteranceId(utterance), miss)));
            assert_eq!(speaker.cancel(key), [UtteranceId(utterance)]);
        }
    }

    /// An utterance more urgent speech interrupted is given again, and its
    /// request lasts as long as the givings that were heard took.
    #[test]
    fn a_request_given_again_after_an_interruption_lasts_as_its_heard_utterances() {
        let says = [request(1, "a b")];
        let speech = [
            utterance(0, Of::Say(1), "a", Some(30_000)),
            utterance(40_000, Of::Ends(1), "b", None),
            utterance(90_000, Of::Ends(1), "b", Some(110_000)),
        ];
        let mut speaker = Speaker::new(Recording::new(&says, &speech));
        say(&mut speaker, 0, 1, OLD);
        let expected = [at_mark(0, 1, 1), at_mark(140_000, 1, 2), ended(140_000, 1)];
        assert_eq!(reached(&mut speaker, 1_000_000), expected);
    }

    /// Words the recording has no request of left are a miss, and are
    /// held, with what follows, until something ends them.
    #[test]
    fn words_with_no_recorded_utterance_left_are_a_miss_and_never_end() {
        let mut speaker = Speaker::new(recording(&[("a b", Some(120_000))]));
        say(&mut speaker, 0, 1, OLD);
        let spoken = speaker.say(SimTime(0), UtteranceId(2), OLD, &marked());
        let miss = SpeechMiss::Unrecorded("a b".to_owned());
        assert_eq!(spoken.expect("no sound").miss, Some(miss));
        let unseen = [UtteranceSegment::text("unseen ")];
        let spoken = speaker.say(SimTime(0), UtteranceId(3), OLD, &unseen);
        let miss = SpeechMiss::Unrecorded("unseen".to_owned());
        assert_eq!(spoken.expect("no sound").miss, Some(miss));
        let expected = [whole(0, 1).to_vec(), vec![at_mark(120_000, 2, 1)]].concat();
        assert_eq!(reached(&mut speaker, 10_000_000), expected);
        assert_eq!(speaker.next_due(), None);
        assert_eq!(speaker.past_cut_off(), None, "its miss was told");
        assert_eq!(speaker.stop_all_speech(), [UtteranceId(2), UtteranceId(3)]);
    }

    /// One NVDA's recording cut off has no end, so is held until something
    /// ends it, and one still held at the end is a miss.
    #[test]
    fn a_text_nvda_was_cut_off_in_never_ends_of_itself() {
        let mut speaker = Speaker::new(recording(&[("a b", None)]));
        say(&mut speaker, 0, 1, OLD);
        assert_eq!(reached(&mut speaker, 10_000_000), [at_mark(0, 1, 1)]);
        let miss = SpeechMiss::PastCutOff("a b".to_owned());
        assert_eq!(speaker.past_cut_off(), Some((UtteranceId(1), miss)));
        assert_eq!(speaker.cancel(KEY), [UtteranceId(1)]);
        assert!(!speaker.is_speaking());
    }

    /// The recording tells when an utterance began and ended, and nothing of
    /// the words between.
    #[test]
    fn a_mark_between_words_cannot_be_timed() {
        let mut speaker = speaker();
        let [a, b] = ["a", "b"].map(UtteranceSegment::text);
        let spoken = speaker.say(SimTime(0), UtteranceId(1), OLD, &[a, mark(1), b]);
        assert_eq!(spoken, Err("the mark 1 between words".to_owned()));
    }

    #[test]
    fn a_key_ends_what_was_said_before_it_once_and_nothing_after() {
        let mut speaker = speaker();
        say(&mut speaker, 0, 1, OLD);
        say(&mut speaker, 0, 2, OLD);
        say(&mut speaker, 0, 3, OLD);
        // The first has ended, the second is being spoken, the third waits.
        let heard = reached(&mut speaker, 180_000);
        assert_eq!(heard.last(), Some(&at_mark(120_000, 2, 1)));
        let cut = speaker.cancel(KEY);
        assert_eq!(cut, [UtteranceId(2), UtteranceId(3)]);
        assert!(say(&mut speaker, 190_000, 4, OLD), "an older latest_key");
        assert_eq!(speaker.next_due(), None);

        assert!(
            !say(&mut speaker, 200_000, 5, KEY),
            "the key's own latest_key"
        );
        let heard = reached(&mut speaker, 1_000_000);
        assert_eq!(heard, whole(200_000, 5));
    }

    /// Unlike a key, stopping all speech sets no `latest_key`: what comes after it is said,
    /// whatever its `latest_key`.
    #[test]
    fn a_cut_ends_what_is_due_and_nothing_after() {
        let mut speaker = speaker();
        say(&mut speaker, 0, 1, OLD);
        say(&mut speaker, 0, 2, OLD);
        let heard = reached(&mut speaker, 60_000);
        assert_eq!(heard, [at_mark(0, 1, 1)]);
        assert_eq!(speaker.stop_all_speech(), [UtteranceId(1), UtteranceId(2)]);
        assert_eq!(speaker.next_due(), None);
        assert!(!say(&mut speaker, 70_000, 3, OLD), "no latest_key");
        let heard = reached(&mut speaker, 1_000_000);
        assert_eq!(heard, whole(70_000, 3));
    }

    /// Dropping stale speech removes what it names that is still held, the one speaking
    /// included, and what follows starts at once; an id already ended is
    /// ignored.
    #[test]
    fn dropping_stale_speech_removes_what_it_names_that_is_held_and_what_follows_moves_up() {
        let mut speaker = speaker();
        say(&mut speaker, 0, 1, OLD);
        say(&mut speaker, 0, 2, OLD);
        say(&mut speaker, 0, 3, OLD);
        say(&mut speaker, 0, 4, OLD);
        // The first has ended, the second is being spoken.
        let heard = reached(&mut speaker, 180_000);
        assert_eq!(heard.last(), Some(&at_mark(120_000, 2, 1)));
        let named = [1, 2, 3].map(UtteranceId);
        let dropped = speaker.drop_stale_speech(SimTime(200_000), &named);
        assert_eq!(dropped, [UtteranceId(2), UtteranceId(3)]);
        let heard = reached(&mut speaker, 1_000_000);
        assert_eq!(heard, whole(200_000, 4));
        assert_eq!(speaker.drop_stale_speech(SimTime(1_000_000), &named), []);
    }

    /// Dropping one waiting utterance as stale keeps the one speaking, and moves up only what
    /// came after the dropped one.
    #[test]
    fn dropping_waiting_stale_speech_keeps_what_is_spoken() {
        let mut speaker = speaker();
        say(&mut speaker, 0, 1, OLD);
        say(&mut speaker, 0, 2, OLD);
        say(&mut speaker, 0, 3, OLD);
        let dropped = speaker.drop_stale_speech(SimTime(10_000), &[UtteranceId(2)]);
        assert_eq!(dropped, [UtteranceId(2)]);
        let heard = reached(&mut speaker, 1_000_000);
        let expected = [whole(0, 1), whole(120_000, 3)].concat();
        assert_eq!(heard, expected);
    }

    #[test]
    fn words_are_joined_as_nvdas_recorder_joins_them() {
        let mut speaker = Speaker::new(Recording::default());
        let mut words = |speech: Vec<UtteranceSegment>| {
            let spoken = speaker.say(SimTime(0), UtteranceId(1), OLD, &speech);
            spoken.expect("no sound").words
        };
        let position = SegmentContent::Position {
            position: 1,
            set_size: Some(4),
        };
        let item = vec![
            UtteranceSegment::label("Inner"),
            UtteranceSegment::new(SegmentContent::NegatedState(State::Selected)),
            UtteranceSegment::new(position),
        ];
        assert_eq!(words(item), "Inner not selected 1 of 4");
        let [one, two] = ["one ", "two\r"].map(UtteranceSegment::text);
        assert_eq!(words(vec![one, two]), "one  two");
        assert_eq!(words(vec![mark(1)]), "");
    }
}
