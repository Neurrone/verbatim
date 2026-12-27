//! What a replay found, as `cargo xtask scenario replay` prints it: the
//! speech held against the recording's, then each miss and departure.

use std::fmt::Write as _;

use crate::Replayed;
use crate::core::Spoken;

/// A replay's verdict.
#[derive(Debug, PartialEq, Eq)]
pub enum Verdict {
    /// It said and played what the recording holds, with no miss.
    Same,
    /// It differs: what to print.
    Differs(String),
}

/// The utterances and the sounds `spoken` holds, in order.
fn heard(spoken: &[Spoken]) -> Vec<&Spoken> {
    let of = |each: &&Spoken| matches!(each, Spoken::Say(..) | Spoken::Sound(_));
    spoken.iter().filter(of).collect()
}

/// What is heard of `spoken`: a sound by its indication, which it is and how
/// loud, and an utterance's words, sounds and pitch where each stands.
fn described(spoken: &Spoken) -> String {
    describe(spoken, |_| true)
}

/// [`described`], for a comparison of two runs: without the marks, whose numbers are
/// one run's, and with the language, where it has one. None for what is not heard.
pub(crate) fn said(spoken: &Spoken) -> Option<String> {
    let text = heard(std::slice::from_ref(spoken)).pop()?;
    let text = describe(text, |item| item.get("Mark").is_none());
    let Spoken::Say(_, content) = spoken else {
        return Some(text);
    };
    match content.pointer("/Say/sequence/language") {
        None | Some(serde_json::Value::Null) => Some(text),
        Some(language) => Some(format!("{text}, in the language {language}")),
    }
}

/// [`described`], of an utterance only the items that are `kept`.
fn describe(spoken: &Spoken, kept: impl Fn(&serde_json::Value) -> bool) -> String {
    let sound = |cue: &serde_json::Value| {
        let of = |field| cue.get(field).unwrap_or(&serde_json::Value::Null);
        let (which, sound, gain) = (of("indication"), of("sound"), of("gain"));
        format!("the sound {which} ({sound}, gain {gain})")
    };
    let item = |item: &serde_json::Value| match (item.get("Text"), item.get("Sound")) {
        (Some(text), _) => text.to_string(),
        (None, Some(cue)) => sound(cue),
        (None, None) => item.to_string(),
    };
    match spoken {
        Spoken::Sound(cue) => sound(cue),
        Spoken::Say(_, content) => {
            let items = content.pointer("/Say/sequence/items");
            let items = items.and_then(serde_json::Value::as_array);
            let items: Vec<String> = items
                .into_iter()
                .flatten()
                .filter(|item| kept(item))
                .map(item)
                .collect();
            format!("the utterance {}", items.join(", "))
        }
        Spoken::StopAll | Spoken::DropStale(_) => format!("{spoken:?}"),
    }
}

/// The verdict on `replayed`: its speech and sounds and its misses. What a
/// departure does is the caller's to judge, by whose recording it is
/// ([`crate::whole::Of`]).
#[must_use]
pub fn verdict(replayed: &Replayed) -> Verdict {
    let mut out = String::new();
    let replays = heard(&replayed.spoken);
    let records = heard(&replayed.recorded);
    let differs = replays != records;
    for at in 0..replays.len().max(records.len()) {
        let (replay, record) = (replays.get(at), records.get(at));
        if replay == record {
            continue;
        }
        let _ = writeln!(out, "heard {}:", at.saturating_add(1));
        let (record, replay) = (
            record.map(|it| (*it, described(it))),
            replay.map(|it| (*it, described(it))),
        );
        // What differs in nothing heard, such as its trace, is shown whole.
        let whole = record.as_ref().map(|(_, text)| text) == replay.as_ref().map(|(_, text)| text);
        for (side, it) in [("recorded", record), ("replayed", replay)] {
            let _ = match it {
                Some((it, text)) if whole => writeln!(out, "  {side} {text}: {it:?}"),
                Some((_, text)) => writeln!(out, "  {side} {text}"),
                None => writeln!(out, "  {side} nothing"),
            };
        }
    }
    for miss in &replayed.judge.misses {
        let _ = writeln!(out, "{miss}");
    }
    for departure in &replayed.judge.departures {
        let _ = writeln!(out, "{departure}");
    }
    for note in &replayed.judge.notes {
        let _ = writeln!(out, "{note}");
    }
    if differs || !replayed.judge.misses.is_empty() {
        Verdict::Differs(out)
    } else {
        Verdict::Same
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn what_is_said_has_its_language_and_no_marks() {
        let items = json!([{"Text": "a"}, {"Mark": {"Speech": 7}}, {"Pitch": 30}]);
        let say = |language| {
            let content = json!({"Say": {"sequence": {"items": items, "language": language}}});
            said(&Spoken::Say(1, content))
        };
        let words = r#"the utterance "a", {"Pitch":30}"#;
        assert_eq!(say(None), Some(words.to_owned()));
        let french = format!(r#"{words}, in the language "fr""#);
        assert_eq!(say(Some("fr")), Some(french));
        assert_eq!(said(&Spoken::StopAll), None);
    }
}
