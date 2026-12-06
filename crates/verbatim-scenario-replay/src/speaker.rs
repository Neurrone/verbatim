//! The speech process: what Verbatim's speech says in words, and how much of
//! it is heard.

use std::collections::VecDeque;

use verbatim_model::peer::Item;
use verbatim_model::{
    KeySeq, SpeechPriority, Theme, ThemeOptions, TraceId, Utterance, UtteranceId, UtteranceSegment,
};
use verbatim_speech::{ActiveTheme, SpeechItem, ThemeHandle, ThemePresenter};
use verbatim_world::SimTime;

/// How long a character takes to say, in microseconds. A recording times only
/// NVDA's utterances, and Verbatim's words differ, so Verbatim's speech is
/// timed at this rate. `tools/nvda-headless/build.py` reads it from here for
/// the NVDA utterances of its hand-written worlds.
const CHARACTER: u64 = 60_000;

/// An utterance as it is spoken.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Spoken {
    pub(crate) words: String,
    /// Whether it is cancelled at once.
    pub(crate) cut: bool,
}

#[derive(Debug)]
pub(crate) struct Speaker {
    presenter: ThemePresenter,
    /// The last key that cancelled speech.
    cancelled: KeySeq,
    /// Each mark and end still to come, and when.
    due: VecDeque<(SimTime, Item)>,
}

impl Speaker {
    pub(crate) fn new() -> Self {
        // With no sound files, every indication is spoken.
        let theme = ActiveTheme::new(Theme::builtin_default(), |_| None, ThemeOptions::default());
        Self {
            presenter: ThemePresenter::new(ThemeHandle::new(theme)),
            cancelled: KeySeq::NONE_YET,
            due: VecDeque::new(),
        }
    }

    /// Takes an utterance.
    ///
    /// # Errors
    ///
    /// The sound it plays, which no replay supports.
    pub(crate) fn say(
        &mut self,
        now: SimTime,
        utterance: UtteranceId,
        fence: KeySeq,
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
        let cut = fence < self.cancelled;
        // It starts as the last one ends.
        let mut at = self.due.back().map_or(now, |(at, _)| *at);
        let mut words = Vec::new();
        for item in self.presenter.flatten(&says, utterance).items {
            match item {
                SpeechItem::Text(text) => {
                    at.0 += CHARACTER * u64::try_from(text.chars().count()).unwrap_or(u64::MAX);
                    words.push(text);
                }
                SpeechItem::Mark(mark) if !cut => {
                    let mark = u32::try_from(mark.0).map_err(|error| error.to_string())?;
                    self.due.push_back((at, Item::Mark { utterance, mark }));
                }
                SpeechItem::Mark(_) | SpeechItem::Pitch(_) => {}
                SpeechItem::Sound(cue) => return Err(format!("the sound {}", cue.indication)),
            }
        }
        if !cut {
            self.due.push_back((at, Item::Ended { utterance }));
        }
        // NVDA's recorder puts a space between all its parts, white space or not.
        let words = words.join(" ").trim().to_owned();
        Ok(Spoken { words, cut })
    }

    /// A key cancels speech. What it ends was all said before it, so has an
    /// older fence.
    pub(crate) fn cancel(&mut self, key: KeySeq) -> Vec<UtteranceId> {
        self.cancelled = key;
        self.cut()
    }

    /// Core cuts all speech, as NVDA's `speech.cancelSpeech` does: what is
    /// due ends now, and what comes after is said.
    pub(crate) fn cut(&mut self) -> Vec<UtteranceId> {
        let due = self.due.drain(..);
        let ended = due.filter_map(|(_, item)| match item {
            Item::Ended { utterance } => Some(utterance),
            _ => None,
        });
        ended.collect()
    }

    /// Core culls `utterances`: each it still holds is dropped, its marks
    /// and end with it, and what was to follow starts that much sooner. The
    /// ones it held, which end now; an id it no longer holds is ignored.
    pub(crate) fn cull(&mut self, now: SimTime, utterances: &[UtteranceId]) -> Vec<UtteranceId> {
        let mut held = Vec::new();
        // How much sooner what follows starts.
        let mut sooner = 0;
        // When the utterance whose items come next starts, as it was due.
        let mut starts = now;
        let due = std::mem::take(&mut self.due);
        for (at, item) in due {
            let (culled, ends) = match &item {
                Item::Mark { utterance, .. } => (utterances.contains(utterance), None),
                Item::Ended { utterance } => (utterances.contains(utterance), Some(*utterance)),
                _ => (false, None),
            };
            if !culled {
                self.due.push_back((SimTime(at.0 - sooner), item));
            } else if let Some(utterance) = ends {
                sooner += at.0 - starts.max(now).0;
                held.push(utterance);
            }
            if ends.is_some() {
                starts = at;
            }
        }
        held
    }

    /// When the next mark or end is reached.
    pub(crate) fn next_due(&self) -> Option<SimTime> {
        self.due.front().map(|(at, _)| *at)
    }

    /// The mark or end that is reached.
    pub(crate) fn reached(&mut self) -> Option<Item> {
        self.due.pop_front().map(|(_, item)| item)
    }
}

#[cfg(test)]
mod tests {
    use verbatim_model::peer::fixtures::text;
    use verbatim_model::{SegmentContent, SpeechMark, State};

    use super::*;

    const OLD: KeySeq = KeySeq::new(1);
    const KEY: KeySeq = KeySeq::new(2);

    fn mark(number: u64) -> UtteranceSegment {
        UtteranceSegment::new(SegmentContent::Mark(SpeechMark(number)))
    }

    /// Two letters, 120 ms long, with a mark between them and one after.
    fn marked() -> [UtteranceSegment; 4] {
        let [a, b] = ["a", "b"].map(UtteranceSegment::text);
        [a, mark(1), b, mark(2)]
    }

    /// Says it at `now`, and whether it is cut at once.
    fn say(speaker: &mut Speaker, now: u64, utterance: u64, fence: KeySeq) -> bool {
        let utterance = UtteranceId(utterance);
        let spoken = speaker.say(SimTime(now), utterance, fence, &marked());
        let spoken = spoken.expect("no sound");
        assert_eq!(spoken.words, "a b");
        spoken.cut
    }

    /// All that is reached by `now`, with when.
    fn reached(speaker: &mut Speaker, now: u64) -> Vec<(u64, String)> {
        let reached = std::iter::from_fn(|| {
            let at = speaker.next_due().filter(|at| at.0 <= now)?;
            Some((at.0, text(&speaker.reached()?)))
        });
        reached.collect()
    }

    fn at_mark(at: u64, utterance: u64, mark: u32) -> (u64, String) {
        let utterance = UtteranceId(utterance);
        (at, text(&Item::Mark { utterance, mark }))
    }

    fn ended(at: u64, utterance: u64) -> (u64, String) {
        let utterance = UtteranceId(utterance);
        (at, text(&Item::Ended { utterance }))
    }

    #[test]
    fn speech_is_spoken_in_turn_to_its_end() {
        let mut speaker = Speaker::new();
        assert!(!say(&mut speaker, 0, 1, OLD));
        assert!(!say(&mut speaker, 10_000, 2, OLD));
        let expected = [
            at_mark(60_000, 1, 1),
            at_mark(120_000, 1, 2),
            ended(120_000, 1),
            at_mark(180_000, 2, 1),
            at_mark(240_000, 2, 2),
            ended(240_000, 2),
        ];
        assert_eq!(reached(&mut speaker, 1_000_000), expected);
        // It starts at once after silence.
        assert!(!say(&mut speaker, 1_000_000, 3, OLD));
        assert_eq!(speaker.next_due(), Some(SimTime(1_060_000)));
    }

    #[test]
    fn a_key_ends_what_was_said_before_it_once_and_nothing_after() {
        let mut speaker = Speaker::new();
        say(&mut speaker, 0, 1, OLD);
        say(&mut speaker, 0, 2, OLD);
        say(&mut speaker, 0, 3, OLD);
        // The first has ended, the second is being spoken, the third waits.
        let heard = reached(&mut speaker, 180_000);
        assert_eq!(heard.last(), Some(&at_mark(180_000, 2, 1)));
        let cut = speaker.cancel(KEY);
        assert_eq!(cut, [UtteranceId(2), UtteranceId(3)]);
        assert!(say(&mut speaker, 190_000, 4, OLD), "an older fence");
        assert_eq!(speaker.next_due(), None);

        assert!(!say(&mut speaker, 200_000, 5, KEY), "the key's own fence");
        let heard = reached(&mut speaker, 1_000_000);
        assert_eq!(heard.last(), Some(&ended(320_000, 5)));
        assert_eq!(heard.len(), 3);
    }

    /// Unlike a key, a cut is no fence: what comes after it is said, whatever
    /// its fence.
    #[test]
    fn a_cut_ends_what_is_due_and_nothing_after() {
        let mut speaker = Speaker::new();
        say(&mut speaker, 0, 1, OLD);
        say(&mut speaker, 0, 2, OLD);
        let heard = reached(&mut speaker, 60_000);
        assert_eq!(heard, [at_mark(60_000, 1, 1)]);
        assert_eq!(speaker.cut(), [UtteranceId(1), UtteranceId(2)]);
        assert_eq!(speaker.next_due(), None);
        assert!(!say(&mut speaker, 70_000, 3, OLD), "no fence");
        let heard = reached(&mut speaker, 1_000_000);
        let expected = [
            at_mark(130_000, 3, 1),
            at_mark(190_000, 3, 2),
            ended(190_000, 3),
        ];
        assert_eq!(heard, expected);
    }

    /// A cull drops what it names that is still held, the one speaking
    /// included, and what follows starts sooner; an id already ended is
    /// ignored.
    #[test]
    fn a_cull_drops_what_it_names_that_is_held_and_what_follows_moves_up() {
        let mut speaker = Speaker::new();
        say(&mut speaker, 0, 1, OLD);
        say(&mut speaker, 0, 2, OLD);
        say(&mut speaker, 0, 3, OLD);
        say(&mut speaker, 0, 4, OLD);
        // The first has ended, the second is being spoken.
        let heard = reached(&mut speaker, 180_000);
        assert_eq!(heard.last(), Some(&at_mark(180_000, 2, 1)));
        let named = [1, 2, 3].map(UtteranceId);
        let culled = speaker.cull(SimTime(200_000), &named);
        assert_eq!(culled, [UtteranceId(2), UtteranceId(3)]);
        let heard = reached(&mut speaker, 1_000_000);
        let expected = [
            at_mark(260_000, 4, 1),
            at_mark(320_000, 4, 2),
            ended(320_000, 4),
        ];
        assert_eq!(heard, expected);
        assert_eq!(speaker.cull(SimTime(1_000_000), &named), []);
    }

    /// A cull of one waiting keeps the one speaking, and moves up only what
    /// came after the culled one.
    #[test]
    fn a_cull_of_waiting_speech_keeps_what_is_spoken() {
        let mut speaker = Speaker::new();
        say(&mut speaker, 0, 1, OLD);
        say(&mut speaker, 0, 2, OLD);
        say(&mut speaker, 0, 3, OLD);
        let culled = speaker.cull(SimTime(10_000), &[UtteranceId(2)]);
        assert_eq!(culled, [UtteranceId(2)]);
        let heard = reached(&mut speaker, 1_000_000);
        let expected = [
            at_mark(60_000, 1, 1),
            at_mark(120_000, 1, 2),
            ended(120_000, 1),
            at_mark(180_000, 3, 1),
            at_mark(240_000, 3, 2),
            ended(240_000, 3),
        ];
        assert_eq!(heard, expected);
    }

    #[test]
    fn words_are_joined_as_nvdas_recorder_joins_them() {
        let mut speaker = Speaker::new();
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
        assert_eq!(words(vec![one, mark(1), two]), "one  two");
        assert_eq!(words(vec![mark(1)]), "");
    }
}
