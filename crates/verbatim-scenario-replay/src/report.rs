//! What a replay found, as `cargo xtask scenario replay` prints it: the
//! speech held against the recording's, then each miss and departure.

use std::fmt::Write as _;

use crate::Replayed;
use crate::core::Spoken;

/// A replay's verdict.
#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    /// It said what the recording said, with no miss.
    Same,
    /// It differs: what to print.
    Differs(String),
}

/// The words of an utterance, as the recording's speech side queued them.
fn words(replayed: &Replayed, id: u64) -> &str {
    replayed
        .words
        .get(&id)
        .map_or("(no words recorded)", String::as_str)
}

/// The utterances `spoken` holds, in order.
fn said(spoken: &[Spoken]) -> Vec<(u64, &serde_json::Value)> {
    spoken
        .iter()
        .filter_map(|each| match each {
            Spoken::Say(id, content) => Some((*id, content)),
            Spoken::StopAll | Spoken::DropStale(_) => None,
        })
        .collect()
}

/// The verdict on `replayed`: its speech and its misses. A departure is
/// listed but fails nothing, since the code may order its hand-offs
/// otherwise than the recorded build did.
#[must_use]
pub fn verdict(replayed: &Replayed) -> Verdict {
    let mut out = String::new();
    let replayed_said = said(&replayed.spoken);
    let recorded_said = said(&replayed.recorded);
    let mut differs = replayed_said.len() != recorded_said.len();
    let longest = replayed_said.len().max(recorded_said.len());
    for at in 0..longest {
        let replay = replayed_said.get(at);
        let record = recorded_said.get(at);
        if replay.map(|(_, content)| *content) == record.map(|(_, content)| *content) {
            continue;
        }
        differs = true;
        let _ = writeln!(out, "utterance {}:", at.saturating_add(1));
        if let Some((id, content)) = record {
            let _ = writeln!(out, "  recorded {} {content}", words(replayed, *id));
        }
        if let Some((_, content)) = replay {
            let _ = writeln!(out, "  replayed {content}");
        }
    }
    for miss in &replayed.judge.misses {
        let _ = writeln!(out, "{miss}");
    }
    for departure in &replayed.judge.departures {
        let _ = writeln!(out, "{departure}");
    }
    for excuse in &replayed.judge.excused {
        let _ = writeln!(out, "{excuse}");
    }
    if differs || !replayed.judge.misses.is_empty() {
        Verdict::Differs(out)
    } else {
        Verdict::Same
    }
}
