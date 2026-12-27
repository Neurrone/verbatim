//! What the synthesizers' hosts were given of each utterance, held against what
//! Core said of it, with no replayed code: the parts of an utterance, joined,
//! are its sequence, each unit once and at its pitch, and no utterance is given
//! after a later one.
//!
//! - **Given again.** What the audio thread was told to drop before it had played
//!   is to be given again, from just after the last of its marks that was
//!   reached, else from where the first part dropped began. Both are lines: the
//!   controls, and what the audio thread did, as speech took it.
//! - **Not held here**: a stretch with no words, which goes to the audio thread
//!   and to no host; and an utterance said before the log's window, of which some
//!   parts may be missing.
//! - **A line that does not read** is found, and never passed over: each message is
//!   read as one of those its route carries, by name, so that a name or a content
//!   that changed cannot make the check do less.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use serde::Deserialize;
use serde::de::IgnoredAny;
use verbatim_model::{SpeechMark, TraceId, UtteranceId};
use verbatim_recording::line::{Kind, Recorded, Sent, Take};
use verbatim_speech::hosting::ToHost;
use verbatim_speech::reducer::{Control, OutputGeneration, Played, ToSpeech};
use verbatim_speech::{IndexMark, SpeechItem, SpeechSequence};
use verbatim_windows_calls::api::route::Route;

use crate::recording::Process;

/// The most of a stretch that is named.
const NAMED: usize = 80;

/// What a sequence holds at one place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum What {
    Character(char),
    /// A character said as one, in the synthesizer's spelling mode.
    Spelled(char),
    /// Silence of this many milliseconds.
    Break(u32),
    Mark(SpeechMark),
    /// The sound of this index among the utterance's.
    Sound(u32),
}

/// One place of a sequence, with the pitch change in force there, so that a part
/// that begins by repeating it says the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Unit {
    what: What,
    pitch: i32,
}

/// `items` laid out, whether they hold each sound or the mark of its place.
fn units(items: &[SpeechItem]) -> Vec<Unit> {
    let mut units = Vec::new();
    let (mut pitch, mut sounds) = (0, 0_u32);
    for item in items {
        let what = match item {
            SpeechItem::Text(text) => {
                let characters = text.chars().map(What::Character);
                units.extend(characters.map(|what| Unit { what, pitch }));
                continue;
            }
            SpeechItem::Character(character) => What::Spelled(*character),
            SpeechItem::Break { milliseconds } => What::Break(*milliseconds),
            SpeechItem::Pitch(change) => {
                pitch = *change;
                continue;
            }
            SpeechItem::Mark(IndexMark::Speech(mark)) => What::Mark(*mark),
            SpeechItem::Mark(IndexMark::Sound(index)) => What::Sound(*index),
            SpeechItem::Sound(_) => {
                let index = sounds;
                sounds = sounds.saturating_add(1);
                What::Sound(index)
            }
        };
        units.push(Unit { what, pitch });
    }
    units
}

/// The start of `units`, to name them.
fn named(units: &[Unit]) -> String {
    let mut named = String::new();
    for unit in units.iter().take(NAMED) {
        // Writing to a string never fails.
        let _ = match unit.what {
            What::Character(character) => write!(named, "{character}"),
            What::Spelled(character) => write!(named, "[character {character}]"),
            What::Break(milliseconds) => write!(named, "[break {milliseconds} ms]"),
            What::Mark(mark) => write!(named, "[mark {}]", mark.0),
            What::Sound(index) => write!(named, "[sound {index}]"),
        };
    }
    format!("{named:?}")
}

/// What became of a part.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fate {
    /// A host has it, or the audio thread, its last mark reached being this.
    Given(Option<SpeechMark>),
    Played,
    Dropped,
}

/// A part given to a host.
#[derive(Debug)]
struct Part {
    generation: OutputGeneration,
    /// Where it begins in its utterance.
    from: usize,
    fate: Fate,
}

/// Where the next part of an utterance is to begin.
#[derive(Clone, Copy, Debug)]
enum Next {
    /// Where the last one ended.
    After(usize),
    /// At its start, or where it is taken up again: what is left there may have
    /// no words, and is then given to no host.
    Afresh(usize),
    /// Nowhere: it ended, or a part was wrong, which is listed.
    Nowhere,
}

/// An utterance Core said.
#[derive(Debug)]
struct Said {
    id: UtteranceId,
    trace: TraceId,
    language: Option<String>,
    units: Vec<Unit>,
    parts: Vec<Part>,
    next: Next,
}

impl Said {
    fn new(sequence: SpeechSequence) -> Self {
        Self {
            id: sequence.utterance,
            trace: sequence.trace_id,
            units: units(&sequence.items),
            language: sequence.language,
            parts: Vec::new(),
            next: Next::Afresh(0),
        }
    }

    fn left(&self, from: usize) -> &[Unit] {
        self.units.get(from..).unwrap_or_default()
    }

    /// Whether a part of it stands: given, and not dropped.
    fn stands(&self) -> bool {
        self.parts.iter().any(|part| part.fate != Fate::Dropped)
    }

    /// A host was given `sequence` as its part `generation`; what is wrong of it.
    fn give(&mut self, generation: OutputGeneration, sequence: &SpeechSequence) -> Option<String> {
        let id = self.id;
        let given = units(&sequence.items);
        let from = match self.next {
            Next::After(from) | Next::Afresh(from) => from,
            Next::Nowhere => {
                let given = named(&given);
                return Some(format!(
                    "a synthesizer was given {given} of utterance {id}, which had ended or gone wrong"
                ));
            }
        };
        let of_it = sequence.trace_id == self.trace && sequence.language == self.language;
        let due = self.left(from);
        if !of_it || !due.starts_with(&given) {
            let wrong = format!(
                "a synthesizer was given {} of utterance {id}, where {} was next",
                named(&given),
                named(due)
            );
            self.next = Next::Nowhere;
            return Some(wrong);
        }
        self.parts.push(Part {
            generation,
            from,
            fate: Fate::Given(None),
        });
        self.next = Next::After(from.saturating_add(given.len()));
        None
    }

    /// The audio thread is to drop each part whose generation is `among` those it
    /// names, of which one that has played is past dropping.
    fn drop_parts(&mut self, among: impl Fn(OutputGeneration) -> bool) {
        let mut again = None;
        for part in &mut self.parts {
            let Fate::Given(reached) = part.fate else {
                continue;
            };
            if !among(part.generation) {
                continue;
            }
            part.fate = Fate::Dropped;
            let after = reached.and_then(|mark| {
                let mark = What::Mark(mark);
                let at = self.units.iter().position(|unit| unit.what == mark);
                at.map(|at| at.saturating_add(1))
            });
            // A part begins past every mark reached before it.
            again = after.or(again).or(Some(part.from));
        }
        if let (Some(again), Next::After(_) | Next::Afresh(_)) = (again, self.next) {
            self.next = Next::Afresh(again);
        }
    }

    /// It was heard to its end; what of it no host was given.
    fn heard(&self) -> Option<String> {
        let left = match self.next {
            Next::After(from) => self.left(from),
            Next::Afresh(from) => {
                let left = self.left(from);
                let words = |unit: &Unit| matches!(unit.what, What::Character(_));
                left.iter().any(words).then_some(left)?
            }
            Next::Nowhere => return None,
        };
        (!left.is_empty()).then(|| {
            let (id, left) = (self.id, named(left));
            format!("utterance {id} was heard, but no synthesizer was given {left} of it")
        })
    }
}

/// What Core tells speech, by the names of [`ToSpeech`]: only what is said is read.
#[derive(Deserialize)]
enum Told {
    Say { sequence: SpeechSequence },
    ApplySpeech(IgnoredAny),
    StopAllSpeech,
    DropStaleSpeech(IgnoredAny),
}

/// What speech's thread does for a host, by the names of
/// [`Effect`](verbatim_speech::reducer::Effect).
#[derive(Deserialize)]
enum ForHost {
    Host(IgnoredAny, ToHost),
    ReadOn(IgnoredAny),
}

/// What speech's thread does for the audio thread, by the same names.
#[derive(Deserialize)]
enum ForAudio {
    Control(Control),
    Lane(IgnoredAny),
}

/// What an "end", "cut" or "failed" line of speech's names.
#[derive(Deserialize)]
struct Ended {
    utterance: UtteranceId,
}

/// What Core said and the hosts were given of it, as a log is read in its order.
#[derive(Default)]
struct Reading {
    /// In the order said, which an utterance's number is not.
    said: Vec<Said>,
    places: BTreeMap<UtteranceId, usize>,
    found: Vec<String>,
}

impl Reading {
    fn say(&mut self, sequence: SpeechSequence) {
        self.places.insert(sequence.utterance, self.said.len());
        self.said.push(Said::new(sequence));
    }

    /// A host was given `sequence` as the part `generation`, in a log that lacks
    /// lines where `windowed`.
    fn give(&mut self, generation: OutputGeneration, sequence: &SpeechSequence, windowed: bool) {
        let id = sequence.utterance;
        let Some(at) = self.places.get(&id).copied() else {
            if !windowed {
                self.found.push(format!(
                    "a synthesizer was given utterance {id}, which Core never said"
                ));
            }
            return;
        };
        let mut later = self.said.iter().skip(at.saturating_add(1));
        if let Some(later) = later.find(|later| later.stands()) {
            let later = later.id;
            self.found.push(format!(
                "a synthesizer was given utterance {id} after the later {later}"
            ));
        }
        let said = self.said.get_mut(at);
        let wrong = said.and_then(|said| said.give(generation, sequence));
        self.found.extend(wrong);
    }

    fn control(&mut self, control: &Control) {
        for said in &mut self.said {
            match control {
                Control::Lowest(lowest) => said.drop_parts(|part| part < *lowest),
                Control::Dropped(range) => said.drop_parts(|part| range.contains(&part)),
                // It drops nothing.
                Control::Pause(_) => {}
            }
        }
    }

    /// What the audio thread did with the part `generation`, as speech took it.
    fn done(&mut self, generation: OutputGeneration, fate: Fate) {
        let mut parts = self.said.iter_mut().flat_map(|said| &mut said.parts);
        let part = parts.find(|part| part.generation == generation);
        if let Some(part) = part.filter(|part| matches!(part.fate, Fate::Given(_))) {
            part.fate = fate;
        }
    }

    /// The utterance `id` ended, `heard` to its end or not.
    fn ended(&mut self, id: UtteranceId, heard: bool) {
        let at = self.places.get(&id);
        let Some(said) = at.and_then(|at| self.said.get_mut(*at)) else {
            return;
        };
        self.found.extend(heard.then(|| said.heard()).flatten());
        said.next = Next::Nowhere;
    }

    /// `item` was handed on by `route`, in a log that lacks lines where `windowed`.
    fn sent(&mut self, route: Route, item: &str, windowed: bool) -> Result<(), serde_json::Error> {
        if route == Route::ToSpeech {
            match serde_json::from_str(item)? {
                Told::Say { sequence } => self.say(sequence),
                Told::ApplySpeech(IgnoredAny)
                | Told::StopAllSpeech
                | Told::DropStaleSpeech(IgnoredAny) => {}
            }
        } else if route == Route::SpeechToHost {
            match serde_json::from_str(item)? {
                ForHost::Host(
                    IgnoredAny,
                    ToHost::Speak {
                        generation,
                        sequence,
                    },
                ) => self.give(generation, &sequence, windowed),
                ForHost::Host(IgnoredAny, ToHost::Cancel(_) | ToHost::SetSetting { .. })
                | ForHost::ReadOn(IgnoredAny) => {}
            }
        } else if route == Route::SpeechToAudio {
            match serde_json::from_str(item)? {
                ForAudio::Control(control) => self.control(&control),
                ForAudio::Lane(IgnoredAny) => {}
            }
        }
        Ok(())
    }

    /// Speech wrote `speech` of what it did.
    fn observed(&mut self, speech: &Recorded) -> Result<(), serde_json::Error> {
        if ["end", "cut", "failed"].contains(&&*speech.what) {
            let ended: Ended = serde_json::from_str(speech.item.text())?;
            self.ended(ended.utterance, speech.what == "end");
        }
        Ok(())
    }
}

/// Each way in which what the hosts were given is not what Core said, and each line
/// this reads whose content does not read as what it names.
pub(super) fn unlike(process: &Process) -> Vec<String> {
    let mut reading = Reading::default();
    let window = process.window_start();
    let lines = process.numbers.iter().zip(&process.lines);
    for (number, line) in lines.skip(window.unwrap_or_default()) {
        let (number, read) = if let Kind::Send(Sent::Hand { route, item }) = &line.kind {
            let read = reading.sent(*route, item.text(), window.is_some());
            (*number, read)
        } else if let Kind::Take(Take::Line(sent)) = &line.kind {
            let done = done(process, sent.get()).map(|done| {
                if let Some((generation, fate)) = done {
                    reading.done(generation, fate);
                }
            });
            (sent.get(), done)
        } else if let Kind::Speech(speech) = &line.kind {
            (*number, reading.observed(speech))
        } else {
            continue;
        };
        if let Err(error) = read {
            reading.found.push(format!(
                "line {number} does not read as what it names: {error}"
            ));
        }
    }
    reading.found
}

/// What became of a part, where the line numbered `sent` says that the audio
/// thread reached a mark of it or its end. None for a line the log's window cut
/// off, which the loader refuses where the log lacks none.
fn done(
    process: &Process,
    sent: u64,
) -> Result<Option<(OutputGeneration, Fate)>, serde_json::Error> {
    let line = process.place(sent).and_then(|at| process.lines.get(at));
    let Some(Kind::Send(Sent::Hand {
        route: Route::SpeechInbox,
        item,
    })) = line.map(|line| &line.kind)
    else {
        return Ok(None);
    };
    let ToSpeech::Played(played) = serde_json::from_str(item.text())? else {
        return Ok(None);
    };
    Ok(match played {
        Played::Mark {
            generation, mark, ..
        } => Some((generation, Fate::Given(Some(mark)))),
        Played::Finished { generation, .. } => Some((generation, Fate::Played)),
        Played::Started { .. }
        | Played::Heard { .. }
        | Played::Room(_)
        | Played::SoundEnded(_)
        | Played::Lost { .. } => None,
    })
}

#[cfg(test)]
#[path = "given_tests.rs"]
mod tests;
