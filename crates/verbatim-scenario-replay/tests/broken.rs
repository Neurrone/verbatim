//! A committed recording, each of its lines that a case names changed in the
//! test, replays otherwise than it says: a read's answer, a held key as Core
//! sends it, a cut as speech took it from the hook, what speech reached of an
//! utterance that was cut, and a caret that was seen to move. Each case first holds that the recording as it was made
//! replays the same.
//!
//! A line taken out is the removal test's
//! (`crates/verbatim-guardian/tests/guardian/removed.rs`), and lines out of
//! their place are the loader's (`crates/verbatim-recording/src/tests`).

#![allow(clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;
use std::path::Path;

use verbatim_recording::ids::LogId;
use verbatim_recording::line::{Kind, Line};
use verbatim_recording::load::{Folder, load_sealed_log};
use verbatim_scenario_replay::parts::split;
use verbatim_scenario_replay::replay;
use verbatim_scenario_replay::report::{Verdict, verdict};

/// The recording of the scenario `name`, under the rewrite's features.
fn recording(name: &str) -> Folder {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../verbatim-core-rewrite/src/features")
        .join(name)
        .join(verbatim_recording_db::DATABASE);
    verbatim_recording_db::load(&path).expect("the committed recording loads")
}

/// Why `folder` replays otherwise than it was recorded, each departure among
/// it; none where it replays the same.
fn differs(folder: Folder) -> Option<String> {
    let split = split(folder).expect("the recording splits by its Cores");
    let mut why = Vec::new();
    for part in split.parts {
        let replayed = replay(part).expect("it replays");
        if let Verdict::Differs(differs) = verdict(&replayed) {
            why.push(differs);
        }
        why.extend(replayed.judge.departures);
    }
    (!why.is_empty()).then(|| why.join("\n"))
}

/// `folder` with each line for which `change` gives another text.
fn changed(mut folder: Folder, change: impl Fn(LogId, &Line, &str) -> Option<String>) -> Folder {
    let mut any = false;
    for log in &mut folder.logs {
        let mut lines: Vec<Line> = log.lines.iter().map(|line| line.line.clone()).collect();
        for line in &mut lines {
            let text = line.text().expect("a line's text");
            if let Some(text) = change(log.id, line, &text) {
                *line = serde_json::from_str(&text).expect("the changed line reads back");
                any = true;
            }
        }
        let blobs = log.blobs.iter();
        let blobs: BTreeMap<_, _> = blobs.map(|(hash, bytes)| (*hash, bytes.to_vec())).collect();
        *log = load_sealed_log(log.id, log.header.clone(), log.lacks, lines, &blobs)
            .expect("the changed log loads");
    }
    assert!(any, "no line to change");
    folder
}

/// Holds that the recording `name` replays the same, and otherwise with each
/// line changed that `change` changes, for a reason that says `why`.
fn noticed(name: &str, why: &str, change: impl Fn(LogId, &Line, &str) -> Option<String>) {
    let whole = recording(name);
    assert_eq!(differs(whole.clone()), None);
    let found = differs(changed(whole, change)).expect("nothing notices the changed lines");
    assert!(found.contains(why), "{found}");
}

/// `text` with the first `from` in it made `to`; none where it holds none.
fn instead(text: &str, from: &str, to: &str) -> Option<String> {
    text.contains(from).then(|| text.replacen(from, to, 1))
}

/// Whether `log` is a reader's, the listener's or an outpost's.
const fn of_a_reader(log: LogId) -> bool {
    matches!(log, LogId::Reader { .. })
}

/// A button's name read as another is said as the other.
#[test]
fn a_changed_answer_is_said() {
    noticed(
        "focus/scenarios/dialog_in_notepad",
        r#"replayed the utterance "Abort button""#,
        |log, line, text| {
            let answer = of_a_reader(log) && matches!(line.kind, Kind::Returned(_));
            answer.then(|| instead(text, r#""Cancel""#, r#""Abort""#))?
        },
    );
}

/// The key that Core holds until its caret is read, and then sends on, is the
/// one its call names.
#[test]
fn another_held_key_sent_on_is_noticed() {
    noticed(
        "editable_text/scenarios/notepad_caret",
        "SendKeys",
        |_, _, text| {
            let sends = text.contains("send_keys");
            sends.then(|| {
                instead(
                    text,
                    r#"{"Held":{"stroke":{"vk":39,"#,
                    r#"{"Held":{"stroke":{"vk":37,"#,
                )
            })?
        },
    );
}

/// A cut that the hook told Core of and never posted to speech is noticed, though
/// speech does the same without it: here speech takes another key's instead.
#[test]
fn a_cut_that_speech_never_took_is_noticed() {
    noticed(
        "editable_text/scenarios/notepad_caret",
        "speech never took the Cancel of key 1,",
        |_, line, text| {
            let takes = matches!(line.kind, Kind::Take(_));
            takes.then(|| instead(text, r#"{"KeyPressed":1}"#, r#"{"KeyPressed":0}"#))?
        },
    );
}

/// The number of the utterance `folder` holds whose text holds `said`.
fn utterance(folder: &Folder, said: &str) -> u64 {
    let mut lines = folder.logs.iter().flat_map(|log| &log.lines);
    lines
        .find_map(|line| {
            let Kind::Speech(speech) = &line.line.kind else {
                return None;
            };
            let item: serde_json::Value = serde_json::from_str(speech.item.text()).ok()?;
            let text = item.get("text")?.as_str()?;
            text.contains(said)
                .then(|| item.get("utterance")?.as_u64())?
        })
        .expect("the utterance")
}

/// Core forgets an utterance of a focus that the next key cut, once speech tells
/// it of the end. Told of the end of one it never said instead, it drops the cut
/// one as stale at the next focus.
#[test]
fn a_cut_utterance_whose_end_is_not_told_is_noticed() {
    let name = "focus/scenarios/dialog_in_notepad";
    let cut = utterance(&recording(name), "Encoding:");
    let ended = |utterance| format!(r#"{{"Spoke":{{"Ended":{{"utterance":{utterance}}}}}}}"#);
    noticed(name, r#"replayed {"DropStaleSpeech":"#, |_, _, text| {
        instead(text, &ended(cut), &ended(u64::MAX))
    });
}

/// A caret that is not found where it was seen to have moved leaves its key
/// waiting, so what it moved by is not said then.
#[test]
fn a_caret_not_yet_moved_keeps_its_key_waiting() {
    noticed(
        "editable_text/scenarios/notepad_caret",
        "\n  recorded the utterance \"l\"\n  replayed nothing",
        |log, line, text| {
            let answer = of_a_reader(log) && matches!(line.kind, Kind::Returned(_));
            let compares = answer
                && text.contains(r#""compare_points":{"Ok":"#)
                && !text.contains(r#""compare_points":{"Ok":0}"#);
            compares.then(|| instead(text, r#""has":{"Ok":true}"#, r#""has":{"Ok":false}"#))?
        },
    );
}
