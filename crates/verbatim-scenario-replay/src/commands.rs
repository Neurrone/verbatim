//! What a recording's speech must hold as a whole, by Core's log alone, which no
//! replayed code makes again: the replay of speech's thread holds each step
//! against its lines, and a step that both made wrongly looks right to it. What the
//! hosts were given is held by [`given`], and the hook's cuts and pauses by [`cuts`].

mod cuts;
mod given;

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;
use verbatim_core_shell_logic::speech::UNPLAYED;
use verbatim_recording::line::{Kind, Line, Sent};
use verbatim_windows_calls::api::route::Route;

use crate::recording::{Process, hand_of};
use crate::world::SPOKEN;

/// Each way in which what `process` said is not whole: an utterance that never
/// ended though one said later was heard; one of which the synthesizers' hosts were
/// given other than what Core said, or out of its order ([`given::unlike`]); a key's
/// cut or pause that speech never took ([`cuts::lost`]); and an event's sound
/// neither played nor said not to be ([`unplayed`]). What was handed on before the
/// log's first line is unknown, and passed over.
pub(crate) fn unlike(process: &Process) -> Vec<String> {
    // In the order said, which an utterance's number is not, each with whether it
    // ended.
    let mut handed: Vec<(u64, bool)> = Vec::new();
    let mut places: BTreeMap<u64, usize> = BTreeMap::new();
    let mut heard = BTreeSet::new();
    let read = |text: &str| serde_json::from_str::<Value>(text).unwrap_or_default();
    for line in &process.lines {
        let id = |item: &Value| item.get("utterance").and_then(Value::as_u64);
        if let Kind::Send(Sent::Hand { route, item }) = &line.kind {
            if *route == Route::ToSpeech
                && let Some(id) = read(item.text()).pointer(SPOKEN).and_then(Value::as_u64)
            {
                places.insert(id, handed.len());
                handed.push((id, false));
            }
        } else if let Kind::Speech(speech) = &line.kind {
            let item = read(speech.item.text());
            let Some(at) = id(&item).and_then(|id| places.get(&id)).copied() else {
                continue;
            };
            match (speech.what.as_str(), handed.get_mut(at)) {
                ("start", _) => drop(heard.insert(at)),
                ("end" | "cut" | "failed", Some((_, ended))) => *ended = true,
                _ => {}
            }
        }
    }
    let mut found = unplayed(process);
    found.extend(given::unlike(process));
    found.extend(cuts::lost(process));
    for (at, (id, ended)) in handed.iter().enumerate() {
        let later = || heard.range(at.saturating_add(1)..).next().is_some();
        if !ended && later() {
            found.push(format!(
                "utterance {id} never ended, though a later one was heard"
            ));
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
/// written its line: the thread's next line says that it was played, or else an
/// [`UNPLAYED`] one, which speech's thread writes, says why it was not.
fn unplayed(process: &Process) -> Vec<String> {
    let mut found = Vec::new();
    let refusals: Vec<Value> = process
        .lines
        .iter()
        .filter_map(|line| {
            let Kind::Speech(speech) = &line.kind else {
                return None;
            };
            let unplayed = (speech.what == UNPLAYED).then_some(speech.item.text())?;
            let item = serde_json::from_str::<Value>(unplayed).ok()?;
            item.get("utterance").cloned()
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
        let refused = event.get("id").is_some_and(|id| refusals.contains(id));
        if !played && !refused {
            found.push(format!("Core reported a sound it never played: {event}"));
        }
    }
    found
}

#[cfg(test)]
#[path = "commands_tests.rs"]
mod tests;
