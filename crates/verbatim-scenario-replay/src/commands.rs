//! What a recording's speech must hold as a whole, by Core's log alone, which no
//! replayed code makes again: the replay of speech's thread holds each step
//! against its lines, and a step that both made wrongly looks right to it. The hook's
//! cuts and pauses are held by [`cuts`]. What a host is given of each utterance is
//! the speech reducer's rule, which its own tests hold
//! (`crates/verbatim-speech/src/reducer/tests/`).

mod cuts;

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;
use serde_json::Value;
use verbatim_core_shell_logic::speech::{
    Began, CUT, END, Ended, FAILED, Played, SOUND, START, UNPLAYED, Unplayed,
};
use verbatim_model::UtteranceId;
use verbatim_protocol::speech::SpeechAsk;
use verbatim_recording::line::{Kind, Line, Sent};
use verbatim_speech::{Reported, SoundTold};
use verbatim_windows_calls::api::route::Route;

use crate::recording::{Process, utterance_of};

/// The line numbered `number`, whose content is not what its name says, as `error`
/// tells.
fn unread(number: u64, error: &serde_json::Error) -> String {
    format!("line {number} does not read as what it names: {error}")
}

/// Each way in which what `process` said is not whole: an utterance that never
/// ended though one said later was heard; a key's
/// cut or pause that speech never took ([`cuts::lost`]); an event's sound
/// neither played nor said not to be, or played and never reported ([`unplayed`]); and each line read for these
/// whose content is not what it names. What was handed on before the
/// log's first line is unknown, and passed over.
pub(crate) fn unlike(process: &Process) -> Vec<String> {
    // In the order said, which an utterance's number is not, each with whether it
    // ended.
    let mut handed: Vec<(UtteranceId, bool)> = Vec::new();
    let mut places: BTreeMap<UtteranceId, usize> = BTreeMap::new();
    let mut heard = BTreeSet::new();
    let mut found = Vec::new();
    for (number, line) in process.numbers.iter().zip(&process.lines) {
        let read = if let Kind::Send(Sent::Hand { route, item }) = &line.kind
            && *route == Route::ToSpeech
        {
            match utterance_of(&line.kind) {
                Some(said) => said.map(|sequence| {
                    places.insert(sequence.utterance, handed.len());
                    handed.push((sequence.utterance, false));
                }),
                // Read to be held to its form.
                None => serde_json::from_str::<SpeechAsk>(item.text()).map(drop),
            }
        } else if let Kind::Speech(speech) = &line.kind
            && speech.what == START
        {
            serde_json::from_str(speech.item.text()).map(|began: Began| {
                heard.extend(places.get(&began.utterance).copied());
            })
        } else if let Kind::Speech(speech) = &line.kind
            && [END, CUT, FAILED].contains(&&*speech.what)
        {
            serde_json::from_str(speech.item.text()).map(|end: Ended| {
                let place = places.get(&end.utterance);
                if let Some((_, ended)) = place.and_then(|at| handed.get_mut(*at)) {
                    *ended = true;
                }
            })
        } else {
            continue;
        };
        found.extend(read.err().map(|error| unread(*number, &error)));
    }
    found.extend(unplayed(process));
    found.extend(cuts::lost(process));
    for (at, (id, ended)) in handed.iter().enumerate() {
        let later = || heard.range(at.saturating_add(1)..).next().is_some();
        if !ended && later() {
            found.push(format!(
                "utterance {} never ended, though a later one was heard",
                id.0
            ));
        }
    }
    found
}

/// Each line of each thread with the thread's next, each with its number, but where
/// the log lacks what came between them. A call that no replayed code makes is
/// none of them.
fn neighbours(process: &Process) -> impl Iterator<Item = [(u64, &Line); 2]> {
    let window = process.window_start().unwrap_or_default();
    let line = |at: usize| Some((*process.numbers.get(at)?, process.lines.get(at)?));
    process.threads.values().flat_map(move |thread| {
        let places = (thread.lines.iter().copied()).filter(|at| {
            let line = process.lines.get(*at);
            line.is_some_and(|line| !process.is_outside(&line.kind))
        });
        let pairs = places.clone().zip(places.skip(1));
        let whole = pairs.filter(move |(at, next)| *at >= window || *next < window);
        whole.filter_map(move |(at, next)| Some([line(at)?, line(next)?]))
    })
}

/// Each event's sound that Core's thread did not give the mixer as soon as it had
/// written its line: the thread's next line says that it was played, or else an
/// [`UNPLAYED`] one, which speech's thread writes, says why it was not. Each sound
/// played with no such line just before it. And each of these lines whose content
/// is not what it names.
fn unplayed(process: &Process) -> Vec<String> {
    let mut found = Vec::new();
    let mut refusals = BTreeSet::new();
    for (number, line) in process.numbers.iter().zip(&process.lines) {
        if let Kind::Speech(speech) = &line.kind
            && speech.what == UNPLAYED
        {
            match serde_json::from_str::<Unplayed>(speech.item.text()) {
                Ok(unplayed) => drop(refusals.insert(unplayed.utterance)),
                Err(error) => found.push(unread(*number, &error)),
            }
        }
    }
    for [(number, line), (after, next)] in neighbours(process) {
        let (event, sounding) = match reported(line) {
            Ok(Some(reported)) => reported,
            Ok(None) => {
                if let Kind::Speech(speech) = &next.kind
                    && speech.what == SOUND
                {
                    let played = speech.item.text();
                    found.push(format!("Core played a sound it never reported: {played}"));
                }
                continue;
            }
            Err(error) => {
                found.push(unread(number, &error));
                continue;
            }
        };
        let played = if let Kind::Speech(speech) = &next.kind
            && speech.what == SOUND
        {
            match serde_json::from_str::<Played>(speech.item.text()) {
                Ok(played) => played.indication == sounding.cue.indication,
                Err(error) => {
                    found.push(unread(after, &error));
                    continue;
                }
            }
        } else {
            false
        };
        if !played && !refusals.contains(&sounding.id) {
            found.push(format!("Core reported a sound it never played: {event}"));
        }
    }
    found
}

/// The sound of the event that `line` reports, whole and as it is read; none where
/// it reports none, or one with no sound.
fn reported(line: &Line) -> Result<Option<(Value, SoundTold)>, serde_json::Error> {
    let Kind::Send(Sent::Hand {
        route: Route::CoreSound,
        item,
    }) = &line.kind
    else {
        return Ok(None);
    };
    let Reported::Sound { sound, .. }: Reported<Value> = serde_json::from_str(item.text())?;
    if sound.is_null() {
        return Ok(None);
    }
    let sounding = SoundTold::deserialize(&sound)?;
    Ok(Some((sound, sounding)))
}

#[cfg(test)]
#[path = "commands_tests.rs"]
mod tests;
