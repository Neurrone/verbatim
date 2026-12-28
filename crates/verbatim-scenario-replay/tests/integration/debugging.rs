//! What a recording holds for debugging is told in plain words, and a recording that
//! holds it replays the same: a committed one, with lines put in that the threads no
//! replay runs write.

use std::process::Command;

use serde_json::{Value, json};
use verbatim_recording::ids::LogId;
use verbatim_recording::line::{Json, Kind, Line, Recorded, Sent};
use verbatim_recording::load::{Folder, Log};
use verbatim_scenario_replay::debugging::told;
use verbatim_scenario_replay::keep::committed;
use verbatim_windows_calls::api::route::Route;

use crate::broken::{differs, instead, recording, reloaded};

/// What `folder` tells under its heading, but for what each recording of a scenario
/// has its own of: the times, and the process of a host that started.
fn lines_of(folder: &Folder) -> Vec<String> {
    let told = told(folder.logs.iter());
    let (heading, lines) = told.split_first().expect("a heading");
    let start = "For debugging, not compared, in milliseconds from the recording's first line";
    assert!(heading.starts_with(start), "{heading}");
    let lines = lines.iter().map(|line| {
        let (_, line) = line.split_once(" ms").expect("its time");
        let line = line.trim_start_matches([':', ',', ' ']);
        let started = line
            .split_once(" Process ")
            .filter(|_| line.contains(" started "));
        started.map_or(line, |(line, _)| line).to_owned()
    });
    lines.collect()
}

/// The log of `folder`'s one Core.
fn core(folder: &mut Folder) -> &mut Log {
    let core = |log: &&mut Log| matches!(log.id, LogId::Core { .. });
    folder.logs.iter_mut().find(core).expect("Core's log")
}

/// A line of each of `kinds`, put into `folder`'s Core's log as it stops: the numbers
/// of the lines before it, which others name, stay as they are.
fn with(mut folder: Folder, kinds: Vec<Kind>) -> Folder {
    let log = core(&mut folder);
    let mut lines: Vec<Line> = log.lines.iter().map(|line| line.line.clone()).collect();
    let stops = |(_, line): &(usize, &Line)| matches!(line.kind, Kind::Stopped(_));
    let stopped = lines.iter().enumerate().find(stops);
    let (at, stopped) = stopped.expect("Core stopped");
    let stopped = stopped.clone();
    let new = kinds.into_iter().map(|kind| Line {
        kind,
        ..stopped.clone()
    });
    lines.splice(at..at, new);
    *log = reloaded(log, lines);
    folder
}

/// The line `what` of speech's thread, of the content `item`.
fn speech(what: &str, item: &Value) -> Kind {
    Kind::Speech(Recorded::of(what, item).expect("its content"))
}

/// A hand-off on `route` of `item`.
fn hand(route: Route, item: &Value) -> Kind {
    let item = Json::of(item).expect("its content");
    Kind::Send(Sent::Hand { route, item })
}

/// `folder` with the first pass that wrote frames after the synthesizer's host
/// started an underrun, and one of three keys of the first that Core sent taken by
/// Windows. The start sound's own passes can come on either side of the host's start.
fn short(mut folder: Folder) -> Folder {
    let log = core(&mut folder);
    let mut lines: Vec<Line> = log.lines.iter().map(|line| line.line.clone()).collect();
    let host =
        |line: &&Line| matches!(&line.kind, Kind::Speech(told) if told.what == "host_started");
    let host = lines.iter().find(host).expect("a host started").t;
    let mut change = |of: fn(&Kind) -> bool, from: &str, to: &str| {
        let found = lines
            .iter_mut()
            .filter(|line| line.t > host && of(&line.kind))
            .find_map(|line| {
                let text = instead(&line.text().expect("its text"), from, to)?;
                *line = serde_json::from_str(&text).expect("it reads back");
                Some(())
            });
        found.expect("a line to change");
    };
    let answer = r#"{"short":{"taken":1,"of":3,"code":5}}"#;
    change(
        |kind| matches!(kind, Kind::Returned(_)),
        r#"{"all":3}"#,
        answer,
    );
    change(
        |kind| matches!(kind, Kind::Pass(_)),
        r#""underrun":false"#,
        r#""underrun":true"#,
    );
    *log = reloaded(log, lines);
    folder
}

/// Each kind there is, one of each, is told in its words, those alike in one line with
/// their count, and none of them is a miss.
#[test]
fn each_kind_is_told_and_replays_the_same() {
    let unplayed = |utterance: u64| {
        speech(
            "unplayed",
            &json!({ "utterance": utterance, "indication": "focus", "why": "why" }),
        )
    };
    let start = json!({ "folder": "C:\\r", "video": true });
    let Some(whole) = recording("focus/scenarios/notepad_keys") else {
        return;
    };
    let folder = with(
        short(whole),
        vec![
            unplayed(7),
            unplayed(8),
            speech(
                "audio_dropped",
                &json!({ "utterance": 7, "why": "why", "pieces": 2, "audio_us": 250_000 }),
            ),
            speech(
                "audio_dropped",
                &json!({ "utterance": null, "why": "lost", "pieces": 1, "audio_us": null }),
            ),
            hand(
                Route::ChildNotEnded,
                &json!({ "child": { "host": 1 }, "pid": 9, "os_error": 5 }),
            ),
            hand(
                Route::ChildNotEnded,
                &json!({ "child": { "reader": 3 }, "pid": 10, "os_error": null }),
            ),
            hand(
                Route::KeysUnrecorded,
                &json!({ "during_another": 2, "with_no_state": 1, "panicked_passed": 1, "panicked_swallowed": 1 }),
            ),
            hand(
                Route::CoreInbox,
                &json!({ "Control": { "StartRecording": start } }),
            ),
            hand(Route::CoreInbox, &json!({ "Control": "StopRecording" })),
            speech(
                "host_ended",
                &json!({ "synth": "espeak", "pid": 9, "host": 1, "code": 3_221_225_477_u32, "why": "its pipe was closed" }),
            ),
        ],
    );
    assert_eq!(differs(folder.clone()), None);
    let expected = r"Core 1 started synthesizer host 1, for espeak.
The audio device ran dry with sound waiting.
Windows took only 1 of the 3 key presses and releases Core sent: Windows' error code 5.
2 times: The sound for focus was not played: why. The first: Utterance 7.
A synthesizer's audio was dropped: why. Utterance 7, 2 pieces, 250 ms long.
A synthesizer's audio was dropped: lost. An utterance already let go of, 1 piece, its length not known.
Windows would not end synthesizer host 1: Windows' error code 5. Process 9.
Windows would not end reader 3: it gave no code. Process 10.
2 times: The keyboard hook passed a key on while still handling another.
The keyboard hook passed a key on, having no state.
The keyboard hook panicked, and passed the key on.
The keyboard hook panicked, and swallowed the key, which Core was to send.
A client asked for a recording with a video, in C:\r.
A client asked for the recording to stop.
Synthesizer host 1 of Core 1, for espeak, ended: its pipe was closed. Process 9, exit code 0xC0000005.
Core 1 ended with exit code 0: it stopped as it was asked to.";
    assert_eq!(lines_of(&folder).join("\n"), expected);
}

/// Each Core's exit is told once, with why it ended, though its code is read twice.
/// The panic of the hook that ended the second is told too.
#[test]
fn each_cores_exit_is_told_once() {
    let Some(whole) = recording("focus/scenarios/core_crashes") else {
        return;
    };
    let lines = lines_of(&whole);
    let expected = "Core 1 started synthesizer host 1, for espeak.
Core 1 ended with exit code 0xC0000005: it crashed.
Core 2 started synthesizer host 1, for espeak.
The keyboard hook panicked, and passed the key on.
Core 2 ended with exit code 4: one of its threads panicked.
Core 3 started synthesizer host 1, for espeak.
Core 3 ended with exit code 0: it stopped as it was asked to.";
    assert_eq!(lines.join("\n"), expected);
}

/// Where there is nothing to tell, one sentence says so.
#[test]
fn nothing_to_tell_is_said() {
    assert_eq!(
        told([].iter()),
        ["For debugging, not compared: nothing to list."]
    );
}

/// A line that is not of the form its writer has now is told, not left out.
#[test]
fn a_line_that_cannot_be_read_is_told() {
    let Some(whole) = recording("focus/scenarios/notepad_keys") else {
        return;
    };
    let folder = with(whole, vec![speech("unplayed", &json!({ "why": "why" }))]);
    let lines = lines_of(&folder);
    let unread = lines
        .iter()
        .filter(|line| line.contains("cannot be read: missing field"));
    assert_eq!(unread.count(), 1, "{lines:#?}");
}

/// `recording open` lists a Core that crashed, and passes all the same: the list is
/// for whoever debugs, and only what the replay compares fails it.
#[test]
fn what_is_listed_leaves_the_exit_code() {
    let Some(opened) = committed("focus/scenarios/core_crashes") else {
        return;
    };
    let replayed = Command::new(env!("CARGO_BIN_EXE_verbatim-scenario-replay"))
        .arg(opened)
        .output()
        .expect("the replay runs");
    let said = String::from_utf8(replayed.stdout).expect("its text");
    assert!(
        said.contains("Core 1 ended with exit code 0xC0000005: it crashed."),
        "{said}"
    );
    assert!(replayed.status.success(), "{}: {said}", replayed.status);
}
