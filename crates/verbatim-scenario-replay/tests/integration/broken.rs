//! A committed recording, each of its lines that a case names changed in the
//! test, replays otherwise than it says: a read's answer, a held key as Core
//! sends it, a cut as speech took it from the hook, the last key Core took, what speech reached of an
//! utterance that was cut, a caret that was seen to move, and a message of Core's as
//! its reader received it. Each case first holds that the recording as it was made
//! replays the same.
//!
//! A line taken out is the removal test's
//! (`crates/verbatim-guardian/tests/guardian/removed.rs`), and lines out of
//! their place are the loader's (`crates/verbatim-recording/src/tests`).

use std::collections::BTreeMap;

use verbatim_recording::ids::{LogId, ReaderRole};
use verbatim_recording::line::{Kind, Line, Sent, Take};
use verbatim_recording::load::{Folder, Log, load_sealed_log};
use verbatim_scenario_replay::judge::Note;
use verbatim_scenario_replay::keep::committed;
use verbatim_scenario_replay::parts::split;
use verbatim_scenario_replay::replay;
use verbatim_scenario_replay::report::{Verdict, verdict};

/// The recording of the scenario `name`, under the rewrite's features; none while
/// it is awaiting one ([`committed`]).
pub(crate) fn recording(name: &str) -> Option<Folder> {
    let path = committed(name)?;
    Some(verbatim_recording_db::load(&path).expect("the committed recording loads"))
}

/// Why `folder` replays otherwise than it was recorded, each departure among
/// it; none where it replays the same.
pub(crate) fn differs(folder: Folder) -> Option<String> {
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

/// `log` with `lines` for its own.
pub(crate) fn reloaded(log: &Log, lines: Vec<Line>) -> Log {
    let blobs = log.blobs.iter();
    let blobs: BTreeMap<_, _> = blobs.map(|(hash, bytes)| (*hash, bytes.to_vec())).collect();
    load_sealed_log(log.id, log.header.clone(), log.lacks, lines, &blobs)
        .expect("the changed log loads")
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
        *log = reloaded(log, lines);
    }
    assert!(any, "no line to change");
    folder
}

/// Holds that the recording `name` replays the same, and otherwise with each
/// line changed that `change` changes, for a reason that says `why`.
fn noticed(name: &str, why: &str, change: impl Fn(LogId, &Line, &str) -> Option<String>) {
    let Some(whole) = recording(name) else {
        return;
    };
    assert_eq!(differs(whole.clone()), None);
    let found = differs(changed(whole, change)).expect("nothing notices the changed lines");
    assert!(found.contains(why), "{found}");
}

/// `text` with the first `from` in it made `to`; none where it holds none.
pub(crate) fn instead(text: &str, from: &str, to: &str) -> Option<String> {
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
        "focus/scenarios/notepad_keys",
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
    noticed("focus/scenarios/notepad_keys", "SendKeys", |_, _, text| {
        let sends = text.contains("send_keys");
        sends.then(|| {
            instead(
                text,
                r#"{"Held":{"stroke":{"vk":39,"#,
                r#"{"Held":{"stroke":{"vk":37,"#,
            )
        })?
    });
}

/// A cut that the hook told Core of and never posted to speech is noticed, though
/// speech does the same without it: here speech takes another key's instead.
#[test]
fn a_cut_that_speech_never_took_is_noticed() {
    noticed(
        "focus/scenarios/notepad_keys",
        "speech never took the Cancel of key 1,",
        |_, line, text| {
            let takes = matches!(line.kind, Kind::Take(_));
            takes.then(|| instead(text, r#"{"KeyPressed":1}"#, r#"{"KeyPressed":0}"#))?
        },
    );
}

/// The last key a run gave Core, which Core lost, is noticed though no later key
/// follows it: Core took what was posted after it. Here Enter chose Exit in
/// Verbatim's menu, of which Windows told Core too.
#[test]
fn the_last_key_core_lost_is_noticed() {
    noticed(
        "gui/scenarios/verbatim_menu_exit",
        "key 5, kb:enter, which the hook gave Core, was never taken",
        |_, line, text| {
            let Kind::Take(Take::Key { seq: 5, item, .. }) = &line.kind else {
                return None;
            };
            let refused = r#"{"wake_refused":{"os_error":null}}"#;
            let key = item.text().starts_with(r#"{"key""#);
            key.then(|| instead(text, item.text(), refused))?
        },
    );
}

/// Of the messages a run's processes never took, a passing replay says each, with
/// what it wrote of one that was never read: Core crashed before it read these.
#[test]
fn a_message_never_taken_is_noted_and_fails_nothing() {
    let Some(whole) = recording("focus/scenarios/core_crashes") else {
        return;
    };
    let split = split(whole).expect("the recording splits by its Cores");
    let crashed = split.parts.into_iter().next().expect("the first Core's");
    let replayed = replay(crashed).expect("it replays");
    assert!(matches!(verdict(&replayed), Verdict::Same));
    let notes = replayed.judge.notes.iter().filter_map(|note| match note {
        Note::Untaken(LogId::Core { .. }, what) => Some(what.as_str()),
        _ => None,
    });
    let notes: Vec<&str> = notes.collect();
    // How many, and which, is as the crash fell, so another recording has others.
    let unread = |note: &&str| {
        note.contains("a message to Core at place ")
            && !note.contains(", read, ")
            && !note.contains("content unknown")
    };
    assert!(notes.iter().any(unread), "{notes:#?}");
}

/// The number of the utterance `folder` holds whose text holds `said`.
fn utterance(folder: &Folder, said: &str) -> u64 {
    let mut lines = folder.logs.iter().flat_map(|log| &log.lines);
    lines
        .find_map(|line| {
            let Kind::Send(Sent::Hand { item, .. }) = &line.line.kind else {
                return None;
            };
            let item: serde_json::Value = serde_json::from_str(item.text()).ok()?;
            let sequence = item.pointer("/Say/sequence")?;
            let mut items = sequence.get("items")?.as_array()?.iter();
            let holds = |text: &str| text.contains(said);
            items
                .any(|item| {
                    item.get("Text")
                        .and_then(|text| text.as_str())
                        .is_some_and(holds)
                })
                .then(|| sequence.get("utterance")?.as_u64())?
        })
        .expect("the utterance")
}

/// Speech's thread tells Core of the end of an utterance that the next key cut. A
/// line that tells of the end of one never said instead is held against what the
/// replayed speech tells, which is what the replayed Core takes.
#[test]
fn a_cut_utterance_whose_end_is_not_told_is_noticed() {
    let name = "focus/scenarios/notepad_keys";
    let Some(whole) = recording(name) else {
        return;
    };
    let cut = utterance(&whole, "Encoding:");
    let ended = |utterance| format!(r#"{{"Spoke":{{"Ended":{{"utterance":{utterance}}}}}}}"#);
    let why = format!("replayed {}, recorded {}", ended(cut), ended(u64::MAX));
    noticed(name, &why, |_, _, text| {
        instead(text, &ended(cut), &ended(u64::MAX))
    });
}

/// A caret that is not found where it was seen to have moved leaves its key
/// waiting, so what it moved by is not said then.
#[test]
fn a_caret_not_yet_moved_keeps_its_key_waiting() {
    noticed(
        "focus/scenarios/notepad_keys",
        "\n  recorded the utterance {\"Character\":\"l\"}\n  replayed nothing",
        |log, line, text| {
            let answer = of_a_reader(log) && matches!(line.kind, Kind::Returned(_));
            let compares = answer
                && text.contains(r#""compare_points":{"Ok":"#)
                && !text.contains(r#""compare_points":{"Ok":0}"#);
            compares.then(|| instead(text, r#""has":{"Ok":true}"#, r#""has":{"Ok":false}"#))?
        },
    );
}

/// A changed speech setting is compared whole, as Core asks it of speech and as
/// speech answers it: another value in either line is noticed.
#[test]
fn another_value_of_a_changed_speech_setting_is_noticed() {
    for (message, is, was) in [
        (
            "ApplySpeech",
            r#"["rate",{"Number":95}]"#,
            r#"["rate",{"Number":90}]"#,
        ),
        ("SpeechApplied", r#""value":95}"#, r#""value":90}"#),
    ] {
        let named = format!(r#"{{"{message}":"#);
        noticed(
            "synth_settings_ring/scenarios/synth_settings_ring",
            &format!("replayed {named}"),
            |_, line, text| {
                let sends = matches!(line.kind, Kind::Send(_)) && text.contains(&named);
                sends.then(|| instead(text, is, was))?
            },
        );
    }
}

/// A message of Core's is compared as its reader received it, whose line alone
/// holds what it said: here the listener's first ping, which follows its
/// rules, with another key handled.
#[test]
fn a_changed_message_of_cores_is_noticed() {
    noticed(
        "focus/scenarios/notepad_keys",
        "Core's message at place 2 differs",
        |log, line, text| {
            let listener = matches!(
                log,
                LogId::Reader {
                    role: ReaderRole::Listener,
                    ..
                }
            );
            let ping = matches!(&line.kind, Kind::Receive(receive) if receive.at.place.get() == 2);
            (listener && ping)
                .then(|| instead(text, r#""handled":"NoneYet""#, r#""handled":{"Through":1}"#))?
        },
    );
}
