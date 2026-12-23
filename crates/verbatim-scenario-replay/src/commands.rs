//! What Core's process asked of its synthesizer and what became of each
//! utterance and each event's sound, held against what Core's thread handed on,
//! by the log alone.
//!
//! No replay runs the speech queue or the synthesizer's thread, so this is all
//! that says a recording's speech after the hand-off is whole. The speech
//! reducer's replay, which makes the commands again, replaces it
//! (`docs/design/speech-reducer.md`).

use std::collections::BTreeSet;

use serde_json::{Value, json};
use verbatim_recording::line::{Kind, Line, Sent};
use verbatim_speech::reducer::PIECE;
use verbatim_windows_calls::api::route::Route;

use crate::recording::{Process, hand_of};
use crate::world::SPOKEN;

/// An utterance handed to speech.
struct Handed {
    id: u64,
    /// The command that has it spoken: its sequence, each sound a mark of its
    /// place.
    command: Value,
    commanded: bool,
    /// What each line of its end says.
    ends: Vec<String>,
}

impl Handed {
    fn new(id: u64, hand: &Value) -> Self {
        let mut command = hand.pointer("/Say/sequence").cloned().unwrap_or_default();
        let items = command.get_mut("items").and_then(Value::as_array_mut);
        let sounds = items
            .into_iter()
            .flatten()
            .filter(|item| item.get("Sound").is_some());
        for (index, sound) in sounds.enumerate() {
            *sound = json!({"Mark": {"Sound": index}});
        }
        Self {
            id,
            command,
            commanded: false,
            ends: Vec::new(),
        }
    }

    fn has_text(&self) -> bool {
        texts(&self.command).next().is_some()
    }

    /// Whether the synthesizer is given it in more than one piece, as a text
    /// longer than one is.
    fn in_pieces(&self) -> bool {
        texts(&self.command).any(|text| text.chars().count() > PIECE.get())
    }
}

/// Each text of `sequence`.
fn texts(sequence: &Value) -> impl Iterator<Item = &str> {
    let items = sequence.get("items").and_then(Value::as_array);
    let items = items.into_iter().flatten();
    items.filter_map(|item| item.get("Text")?.as_str())
}

/// Each way in which `process`'s commands to its synthesizer, or the ends of its
/// utterances, are not those of what was handed to speech: a command of another
/// sequence, or out of the order handed on, but for a resend; an utterance that
/// ended twice, that ended with later speech heard and no end of its own, or that
/// was spoken to its end uncommanded, where the synthesizer takes commands; and
/// an event's sound neither played nor said not to be ([`unplayed`]), or an
/// ending told to Core that has no line ([`unended`]). What
/// was handed on before the log's first line is unknown, and passed over. Each
/// host there is places marks and changes pitch itself, so one command holds an
/// utterance whole, but for one with a long text, whose pieces are not compared.
pub(crate) fn unlike(process: &Process) -> Vec<String> {
    let mut handed: Vec<Handed> = Vec::new();
    let mut found = unplayed(process);
    found.extend(unended(process));
    let mut last = 0;
    let mut heard = BTreeSet::new();
    let mut commands = false;
    for line in &process.lines {
        if let Some(hand) = hand_of(&line.kind)
            && let Ok(hand) = serde_json::from_str::<Value>(hand)
            && let Some(id) = hand.pointer(SPOKEN).and_then(Value::as_u64)
        {
            handed.push(Handed::new(id, &hand));
            continue;
        }
        let place = |id: u64| handed.iter().rposition(|said| said.id == id);
        if let Kind::Send(Sent::Hand {
            route: Route::SpeechToHost,
            item: command,
        }) = &line.kind
        {
            let command = serde_json::from_str::<Value>(command.text()).unwrap_or_default();
            let Some(speak) = command.pointer("/Host/1/Speak/sequence") else {
                if command.is_null() || command.pointer("/Host/1/Speak").is_some() {
                    found.push(format!("a synthesizer's command does not read: {command}"));
                }
                continue;
            };
            commands = true;
            let id = speak.get("utterance").and_then(Value::as_u64);
            let Some(at) = id.and_then(place) else {
                if process.window_start().is_none() {
                    found.push(format!(
                        "the synthesizer was given what Core never said: {speak}"
                    ));
                }
                continue;
            };
            if at < last {
                found.push(format!(
                    "the synthesizer was given out of its order: {speak}"
                ));
            }
            last = last.max(at);
            if let Some(said) = handed.get_mut(at) {
                said.commanded = true;
                if said.command != *speak && !said.in_pieces() {
                    found.push(format!(
                        "the synthesizer was given {speak}, where Core said {}",
                        said.command
                    ));
                }
            }
        } else if let Kind::Speech(speech) = &line.kind {
            let item = serde_json::from_str::<Value>(speech.item.text()).unwrap_or_default();
            let id = item.get("utterance").and_then(Value::as_u64);
            let Some(at) = id.and_then(place) else {
                continue;
            };
            match (speech.what.as_str(), handed.get_mut(at)) {
                ("start", _) => {
                    heard.insert(at);
                }
                ("end" | "cut" | "failed", Some(said)) => said.ends.push(speech.what.clone()),
                _ => {}
            }
        }
    }
    for (at, said) in handed.iter().enumerate() {
        let id = said.id;
        match said.ends.as_slice() {
            [] if heard.range(at.saturating_add(1)..).next().is_some() => {
                found.push(format!(
                    "utterance {id} never ended, though a later one was heard"
                ));
            }
            [] => {}
            [end] => {
                if commands && end == "end" && said.has_text() && !said.commanded {
                    found.push(format!(
                        "utterance {id} was heard, but no synthesizer was given it"
                    ));
                }
            }
            [..] => found.push(format!(
                "utterance {id} ended more than once: {:?}",
                said.ends
            )),
        }
    }
    found
}

/// Each line of each thread with the thread's next, but where the log lacks what
/// came between them.
fn neighbours(process: &Process) -> impl Iterator<Item = (&Line, &Line)> {
    let window = process.window_start().unwrap_or_default();
    process.threads.values().flat_map(move |thread| {
        let places = thread.lines.iter().copied();
        let pairs = places.clone().zip(places.skip(1));
        let whole = pairs.filter(move |(at, next)| *at >= window || *next < window);
        whole.filter_map(|(at, next)| Some((process.lines.get(at)?, process.lines.get(next)?)))
    })
}

/// Each event's sound that Core's thread did not give the mixer as soon as it had
/// written its line: the thread's next line says that it was played, or else a
/// fault, which speech's thread writes, says why it was not.
fn unplayed(process: &Process) -> Vec<String> {
    let mut found = Vec::new();
    let faults: Vec<Value> = process
        .lines
        .iter()
        .filter_map(|line| {
            let Kind::Speech(speech) = &line.kind else {
                return None;
            };
            let item = serde_json::from_str::<Value>(speech.item.text()).ok()?;
            item.pointer("/SoundUnplayed/utterance").cloned()
        })
        .collect();
    for (line, next) in neighbours(process) {
        let Some(event) = hand_of(&line.kind)
            .and_then(|hand| serde_json::from_str::<Value>(hand).ok())
            .and_then(|hand| hand.pointer("/Sound/sound").cloned())
            .filter(|sound| !sound.is_null())
        else {
            continue;
        };
        let played = if let Kind::Speech(speech) = &next.kind {
            let item = serde_json::from_str::<Value>(speech.item.text());
            let item = item.unwrap_or_default();
            speech.what == "sound" && item.get("indication") == event.get("indication")
        } else {
            false
        };
        let refused = event.get("id").is_some_and(|id| faults.contains(id));
        if !played && !refused {
            found.push(format!("Core reported a sound it never played: {event}"));
        }
    }
    found
}

/// Each ending that a thread of speech told Core of without having written the
/// utterance's end just before, whoever said it and when.
fn unended(process: &Process) -> Vec<String> {
    let mut found = Vec::new();
    for (before, line) in neighbours(process) {
        let Some(told) = hand_of(&line.kind)
            .and_then(|hand| serde_json::from_str::<Value>(hand).ok())
            .and_then(|hand| hand.pointer("/Spoke/Ended/utterance").cloned())
        else {
            continue;
        };
        let written = if let Kind::Speech(speech) = &before.kind {
            let item = serde_json::from_str::<Value>(speech.item.text()).unwrap_or_default();
            matches!(speech.what.as_str(), "end" | "cut" | "failed")
                && item.get("utterance") == Some(&told)
        } else {
            false
        };
        if !written {
            found.push(format!(
                "Core was told that utterance {told} ended, by no line"
            ));
        }
    }
    found
}

#[cfg(test)]
#[path = "commands_tests.rs"]
mod tests;
