//! What a recorded run of a scenario said, step by step, held to the
//! scenario's snapshot by the comparison the live run uses
//! ([`verbatim_scenario::held`]).
//!
//! - The speech is the recording's: what Core's thread handed speech and played
//!   and how each utterance ended, the Cores in order. [`crate::whole::check`]
//!   holds what the replayed Core says to it.
//! - The runner's markers bound the steps: what was queued belongs to the last
//!   step marked by then. What came before the first marker or after the end
//!   marker is no step's.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Display};

use serde::Deserialize;
use verbatim_protocol::peer::recording::RecordingLevel;
use verbatim_recording::ids::LogId;
use verbatim_recording::line::{Kind, Recorded};
use verbatim_recording::load::Folder;
use verbatim_recording::markers::{Did, PlacedMarker};
use verbatim_recording::start::Start;
use verbatim_scenario::held::{Ending, Held, Level, Run, Said, ends_with_the_reader};
use verbatim_scenario::scenario::{Scenario, Step};
use verbatim_scenario::speech::{Expected, Steps};
use verbatim_speech::thread::{Began, CUT, END, Ended, FAILED, Played, SOUND, START};

use crate::recording::utterance_of;

/// Why a recording's speech is not its scenario's.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Unheard {
    /// The scenario has no snapshot to hold it to.
    NoSnapshot,
    /// The runner marked nothing in it.
    Unmarked,
    /// Its markers are of these two runs.
    TwoRuns(String, String),
    /// The runner's steps, first, are not the scenario's, second.
    OtherSteps(Vec<String>, Vec<String>),
    /// This Core's log says no level whose announcement is known, but this.
    NoLevel(LogId, Option<String>),
    /// Two of its Cores recorded at different levels.
    TwoLevels(Level, Level),
    /// A `speech` line does not read back.
    Unread {
        /// Its log.
        log: LogId,
        /// Its number.
        n: u64,
        /// Why.
        why: String,
    },
    /// What a step said is not what the snapshot holds.
    Step {
        /// The step's heading.
        step: String,
        /// What differs.
        why: String,
    },
}

impl Display for Unheard {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoSnapshot => f.write_str("the scenario has no snapshot to hold its speech to"),
            Self::Unmarked => f.write_str("the runner marked no step in it"),
            Self::TwoRuns(one, other) => {
                write!(f, "its markers are of two runs, {one} and {other}")
            }
            Self::OtherSteps(marked, steps) => write!(
                f,
                "the runner marked\n  {}\nand the scenario's steps are\n  {}",
                marked.join("\n  "),
                steps.join("\n  ")
            ),
            Self::NoLevel(core, Some(level)) => write!(f, "{core} recorded at {level}"),
            Self::NoLevel(core, None) => write!(f, "{core} does not say what it recorded at"),
            Self::TwoLevels(one, other) => write!(
                f,
                "its Cores recorded at two levels, {} and {}",
                one.name(),
                other.name()
            ),
            Self::Unread { log, n, why } => {
                write!(f, "{log}, line {n}: its speech does not read back: {why}")
            }
            Self::Step { step, why } => write!(f, "{step}: {why}"),
        }
    }
}

/// Holds what `folder` says, its steps bounded by `markers`, to `snapshot`,
/// the one of `scenario`.
///
/// # Errors
///
/// The first thing that differs.
pub fn held_to(
    folder: &Folder,
    markers: &[PlacedMarker],
    scenario: &Scenario,
    snapshot: Option<Steps<Expected>>,
) -> Result<(), Unheard> {
    let snapshot = snapshot.ok_or(Unheard::NoSnapshot)?;
    let run = Run {
        token: token(markers)?,
        level: Some(level(folder)?),
    };
    let steps = marked(markers, scenario)?;
    let said = said(folder)?;
    let mut held = Held::new(scenario, Some(snapshot), run);
    for (place, step) in steps.iter().enumerate() {
        let until = steps.get(place.saturating_add(1)).map(|next| next.0);
        let (from, Some(step)) = step else { break };
        let here: Vec<Said> = said
            .iter()
            .filter(|(at, _)| at >= from && until.is_none_or(|until| *at < until))
            .map(|(_, said)| said.clone())
            .collect();
        held.step(step, &here).map_err(|why| Unheard::Step {
            step: step.heading(),
            why,
        })?;
    }
    Ok(())
}

/// The token of the one run that made `markers`.
pub(crate) fn token(markers: &[PlacedMarker]) -> Result<String, Unheard> {
    let first = &markers.first().ok_or(Unheard::Unmarked)?.marker.run;
    match markers.iter().find(|placed| placed.marker.run != *first) {
        Some(other) => Err(Unheard::TwoRuns(first.clone(), other.marker.run.clone())),
        None => Ok(first.clone()),
    }
}

/// When each of `scenario`'s steps began, by `markers`, and when the last
/// ended, which has no step: `markers` name them all in order, and no end only
/// where the last step's is the reader's own.
fn marked<'a>(
    markers: &[PlacedMarker],
    scenario: &'a Scenario,
) -> Result<Vec<(u64, Option<&'a Step>)>, Unheard> {
    let did = markers.iter().map(|placed| &placed.marker.did);
    let mut steps: Vec<Did> = scenario
        .steps
        .iter()
        .map(|step| Did::Step {
            name: step.name(),
            act: step.words(),
        })
        .collect();
    if !ends_with_the_reader(&scenario.steps) {
        steps.push(Did::End);
    }
    if !did.clone().eq(&steps) {
        return Err(Unheard::OtherSteps(
            did.map(ToString::to_string).collect(),
            steps.iter().map(ToString::to_string).collect(),
        ));
    }
    let steps = scenario.steps.iter().map(Some).chain([None]);
    Ok(markers.iter().map(|placed| placed.t).zip(steps).collect())
}

/// The level every Core of `folder` recorded at, as its command line says.
fn level(folder: &Folder) -> Result<Level, Unheard> {
    let mut found = None;
    for log in &folder.logs {
        if !matches!(log.id, LogId::Core { .. }) {
            continue;
        }
        let named = log.lines.iter().find_map(|numbered| {
            let Kind::Process(process) = &numbered.line.kind else {
                return None;
            };
            let Start::Core(core) = &process.start else {
                return None;
            };
            let mut arguments = core
                .arguments
                .iter()
                .map(verbatim_recording::utf16::Utf16::lossy);
            arguments.find(|argument| argument == RecordingLevel::FLAG)?;
            arguments.next()
        });
        let level = named
            .as_deref()
            .and_then(|name| RecordingLevel::parse(name.as_ref()))
            .map(|level| match level {
                RecordingLevel::Detailed => Level::Detailed,
                RecordingLevel::Video => Level::Video,
            })
            .ok_or(Unheard::NoLevel(log.id, named))?;
        match found {
            Some(before) if before != level => return Err(Unheard::TwoLevels(before, level)),
            Some(_) | None => found = Some(level),
        }
    }
    // A recording with no Core has no steps' speech either.
    found.ok_or(Unheard::NoLevel(LogId::Guardian, None))
}

/// What `folder`'s Cores said, each Core after the one before it, with when it
/// was handed on or played.
fn said(folder: &Folder) -> Result<Vec<(u64, Said)>, Unheard> {
    let mut cores: Vec<_> = folder
        .logs
        .iter()
        .filter_map(|log| match log.id {
            LogId::Core { generation, .. } => Some((generation, log)),
            LogId::Guardian | LogId::Reader { .. } => None,
        })
        .collect();
    cores.sort_by_key(|(generation, _)| *generation);
    let mut said = Vec::new();
    for (_, log) in cores {
        // Each utterance's place in `said`: a Core gives each its own number.
        let mut places = BTreeMap::new();
        let mut started = BTreeSet::new();
        for numbered in &log.lines {
            let unread = |error: serde_json::Error| Unheard::Unread {
                log: log.id,
                n: numbered.n.get(),
                why: error.to_string(),
            };
            // Core's thread's other hand-offs to speech say nothing.
            if let Some(sequence) = utterance_of(&numbered.line.kind) {
                let sequence = sequence.map_err(unread)?;
                places.insert(sequence.utterance, said.len());
                let text = sequence.text();
                let at = numbered.line.t;
                said.push((at, Said::Utterance { text, ending: None }));
                continue;
            }
            let Kind::Speech(speech) = &numbered.line.kind else {
                continue;
            };
            match &*speech.what {
                START => {
                    let Began { utterance, at: _ } = item(speech).map_err(unread)?;
                    started.insert(utterance);
                }
                END | CUT | FAILED => {
                    let Ended {
                        utterance,
                        ending: ended,
                        at: _,
                    } = item(speech).map_err(unread)?;
                    let place = places
                        .get(&utterance)
                        .and_then(|place| said.get_mut(*place));
                    if let Some((_, Said::Utterance { ending, .. })) = place {
                        *ending = Some(Ending::of(ended, started.contains(&utterance)));
                    }
                }
                SOUND => {
                    let Played { indication, at } = item(speech).map_err(unread)?;
                    said.push((at.0, Said::Sound(indication)));
                }
                // What is no utterance's start or end, as each mark it reached.
                _ => {}
            }
        }
    }
    Ok(said)
}

/// What `speech` holds.
fn item<'a, T: Deserialize<'a>>(speech: &'a Recorded) -> Result<T, serde_json::Error> {
    serde_json::from_str(speech.item.text())
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use verbatim_audio::{Sound, SoundId};
    use verbatim_model::{SpeechMark, UtteranceId};
    use verbatim_recording::line::Sent;
    use verbatim_speech::{IndexMark, SoundCue, SpeechItem, SpeechSequence};
    use verbatim_windows_calls::api::route::Route;

    use super::*;

    /// An utterance read back from its line has the words and the sounds of the one
    /// handed on, though the line holds no samples.
    #[test]
    fn a_recorded_utterance_has_the_words_of_the_live_one() {
        let sound = SoundCue {
            indication: "spelling-error".to_owned(),
            sound: Arc::new(Sound::silent(SoundId::Tone {
                frequency_hz: 440,
                duration_ms: 20,
            })),
            gain: 1.0,
        };
        let sequence = SpeechSequence {
            utterance: UtteranceId(1),
            trace_id: "core-1:1".parse().unwrap(),
            language: None,
            items: vec![
                SpeechItem::Text("Alt+ ".to_owned()),
                SpeechItem::Character('F'),
                SpeechItem::Mark(IndexMark::Speech(SpeechMark(1))),
                SpeechItem::Pitch(30),
                SpeechItem::Character('B'),
                SpeechItem::Sound(sound),
                SpeechItem::Pitch(0),
            ],
        };
        let item = serde_json::json!({"Say": {"sequence": &sequence}});
        let item = serde_json::from_value(item).unwrap();
        let line = Kind::Send(Sent::Hand {
            route: Route::ToSpeech,
            item,
        });
        let recorded = utterance_of(&line).expect("an utterance").unwrap();
        assert_eq!(sequence.text(), "Alt+ F B sound: spelling-error");
        assert_eq!(recorded.text(), sequence.text());
    }

    /// Every Core of a recording recorded at one level, whose announcement the first
    /// step says: a second level is refused, whichever came first.
    #[test]
    fn cores_that_recorded_at_two_levels_are_refused() {
        use std::num::NonZeroU32;
        use verbatim_recording::memory::Memory;
        use verbatim_recording::start::{CoreStart, FileRead};
        use verbatim_recording::utf16::Utf16;
        let core = |(generation, level): (u32, RecordingLevel)| {
            let id = LogId::Core {
                pid: NonZeroU32::MIN,
                generation: NonZeroU32::new(generation).unwrap(),
            };
            let mut log = Memory::start(id).unwrap().log().unwrap();
            for line in &mut log.lines {
                if let Kind::Process(process) = &mut line.line.kind {
                    process.start = Start::Core(CoreStart {
                        arguments: [RecordingLevel::FLAG, level.name()].map(Utf16::from).into(),
                        folder: Utf16::from(""),
                        settings: FileRead::Code(2),
                        variables: Vec::new(),
                    });
                }
            }
            log
        };
        let of = |one, other| {
            let logs = [(1, one), (2, other)].map(core).into();
            level(&Folder { logs })
        };
        let (detailed, video) = (RecordingLevel::Detailed, RecordingLevel::Video);
        assert_eq!(of(video, video), Ok(Level::Video));
        for (one, other, first, second) in [
            (detailed, video, Level::Detailed, Level::Video),
            (video, detailed, Level::Video, Level::Detailed),
        ] {
            assert_eq!(of(one, other), Err(Unheard::TwoLevels(first, second)));
        }
    }
}
