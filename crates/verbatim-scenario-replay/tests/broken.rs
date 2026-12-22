//! Each of the replay's checks, shown failing on a copy of a committed
//! recording broken in the test, and holding on the recording as it was made. Each is
//! ignored until the scenarios are recorded in the current format, a sealed
//! `recording.sqlite` of compact lines.

#![allow(
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::string_slice,
    clippy::unwrap_used
)]

use std::collections::BTreeMap;
use std::path::Path;
use std::sync::LazyLock;

use verbatim_recording::blob::Hash;
use verbatim_recording::ids::LogId;
use verbatim_recording::line::{Line, header_text};
use verbatim_recording::load::{Folder, load_sealed_log, sealed_header};
use verbatim_recording::recorder::hash_of;
use verbatim_scenario_replay::checks::Base;
use verbatim_scenario_replay::parts::{Part, split};
use verbatim_scenario_replay::report::{Verdict, verdict};
use verbatim_scenario_replay::{Replayed, replay};

/// The sealed database of the scenario in `folder`, under the rewrite's
/// features, loaded.
fn sealed(folder: &str) -> Folder {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../verbatim-core-rewrite/src/features")
        .join(folder)
        .join(verbatim_recording_db::DATABASE);
    verbatim_recording_db::load(&path).expect("the committed recording loads")
}

/// The recording `folder` as lines of text, its header first, so that a
/// test breaks a line as it would read it.
fn text_of(folder: &Folder) -> String {
    let mut text = header_text(&folder.logs[0].header).expect("the header");
    for log in &folder.logs {
        for numbered in &log.lines {
            text.push_str(&numbered.line.text().expect("a line"));
        }
    }
    text
}

/// Notepad's Open dialog, whose held Tab stops at its Cancel button,
/// recorded on the rewrite.
static SEALED: LazyLock<Folder> = LazyLock::new(|| sealed("focus/scenarios/dialog_in_notepad"));

/// [`SEALED`] as text.
static RECORDING: LazyLock<String> = LazyLock::new(|| text_of(&SEALED));

/// Replays `text`, the lines of `folder` as [`text_of`] gives them, each
/// log loaded by the loader's rules, its blobs the database's and
/// `added`.
fn replay_of(folder: &Folder, text: &str, added: &[Vec<u8>]) -> Result<Replayed, String> {
    let mut blobs: BTreeMap<Hash, Vec<u8>> = folder
        .logs
        .iter()
        .flat_map(|log| log.blobs.iter())
        .map(|(hash, bytes)| (*hash, bytes.to_vec()))
        .collect();
    blobs.extend(added.iter().map(|bytes| (hash_of(bytes), bytes.clone())));
    let mut lines = text.split('\n').filter(|line| !line.is_empty());
    let header = sealed_header(lines.next().ok_or("no header")?.as_bytes())
        .map_err(|error| error.to_string())?;
    let mut by_log: BTreeMap<LogId, Vec<Line>> = BTreeMap::new();
    for text in lines {
        let line: Line = serde_json::from_str(text).map_err(|error| error.to_string())?;
        by_log.entry(line.p).or_default().push(line);
    }
    let logs = by_log
        .into_iter()
        .map(|(id, lines)| load_sealed_log(id, header.clone(), None, lines, &blobs))
        .collect::<Result<_, _>>()
        .map_err(|error| error.to_string())?;
    replay(part_of(Folder { logs })).map_err(|error| error.to_string())
}

/// The one Core's part of `folder`.
fn part_of(folder: Folder) -> Part {
    let split = split(folder).expect("the recording splits by its Cores");
    assert_eq!(split.coreless, [], "readers of a Core not recorded");
    let [part] = <[Part; 1]>::try_from(split.parts).expect("the recording holds one Core");
    part
}

/// Replays `text`, [`RECORDING`] as a test changed it.
fn replay_text(text: &str) -> Result<Replayed, String> {
    replay_of(&SEALED, text, &[])
}

/// The recording's lines, each changed by `change`, which says whether it
/// changed any; at least one must change.
fn broken(change: impl Fn(usize, &str) -> Option<String>) -> String {
    let mut changed = false;
    let lines: Vec<String> = RECORDING
        .split('\n')
        .enumerate()
        .map(|(at, line)| match change(at, line) {
            Some(new) => {
                changed = true;
                new
            }
            None => line.to_owned(),
        })
        .collect();
    assert!(changed, "the test's change found no line to change");
    lines.join("\n")
}

/// The recording as made replays with its speech, no miss and no
/// departure, and holds through the checkpoint check and the
/// start-at-each-checkpoint check.
#[test]
#[ignore = "needs the scenarios recorded in the current format; unskipped when they are recorded after the typed protocol's parts 2 and 3"]
fn the_recording_as_made_replays_exactly() {
    let replayed = replay_text(&RECORDING).expect("it loads");
    assert_eq!(verdict(&replayed), Verdict::Same);
    assert_eq!(replayed.judge.departures, Vec::<String>::new());
    let part = part_of(SEALED.clone());
    let base = Base::of(&part, None).expect("it replays");
    base.restored_at_quiet_turns()
        .expect("the checkpoint check");
    base.replay_from_each_checkpoint()
        .expect("the start-at-each-checkpoint check");
}

/// An answer changed, a button's name read as another, changes what Core
/// says.
#[test]
#[ignore = "needs the scenarios recorded in the current format; unskipped when they are recorded after the typed protocol's parts 2 and 3"]
fn a_changed_answer_fails_on_speech() {
    let text = broken(|_, line| {
        (line.contains(r#","a":"#) && line.contains(r#""Cancel""#))
            .then(|| line.replace(r#""Cancel""#, r#""Abort""#))
    });
    let replayed = replay_text(&text).expect("it loads");
    let Verdict::Differs(differs) = verdict(&replayed) else {
        panic!("a changed answer replays the same");
    };
    assert!(differs.contains(r#""Label":"Abort""#), "{differs}");
}

/// A call made with arguments the recording never saw is a miss: Core's
/// read of a window's class, recorded of another window.
#[test]
#[ignore = "needs the scenarios recorded in the current format; unskipped when they are recorded after the typed protocol's parts 2 and 3"]
fn a_call_the_recording_lacks_is_a_miss() {
    let text = broken(|_, line| {
        if !line.contains(r#""p":"core"#) || !line.contains(r#""c":["windows class_name","#) {
            return None;
        }
        let mut read: serde_json::Value = serde_json::from_str(line).ok()?;
        let window = read["c"][1].as_u64()?;
        read["c"][1] = serde_json::json!(window + 1);
        Some(read.to_string())
    });
    let replayed = replay_text(&text).expect("it loads");
    assert!(
        replayed
            .judge
            .misses
            .iter()
            .any(|miss| miss.contains("ClassName")),
        "{:?}",
        replayed.judge.misses
    );
    assert!(matches!(verdict(&replayed), Verdict::Differs(_)));
}

/// A line dropped shifts every later line's number, so the recording no
/// longer loads.
#[test]
#[ignore = "needs the scenarios recorded in the current format; unskipped when they are recorded after the typed protocol's parts 2 and 3"]
fn a_dropped_line_fails_to_load() {
    let dropped = RECORDING
        .split('\n')
        .position(|line| line.contains(r#""p":"outpost"#) && line.contains(r#","a":"#))
        .expect("an outpost's answer");
    let text: Vec<&str> = RECORDING
        .split('\n')
        .enumerate()
        .filter(|(at, _)| *at != dropped)
        .map(|(_, line)| line)
        .collect();
    assert!(replay_text(&text.join("\n")).is_err());
}

/// Two items Core took swapped, out of the order it took them, depart from
/// the recording, though the speech may stay the same.
#[test]
#[ignore = "needs the scenarios recorded in the current format; unskipped when they are recorded after the typed protocol's parts 2 and 3"]
fn items_out_of_order_depart() {
    let lines: Vec<&str> = RECORDING.split('\n').collect();
    let is_core_take = |line: &str| line.contains(r#""p":"core"#) && line.contains(r#","tk":"#);
    let first = (1..lines.len())
        .find(|at| is_core_take(lines[*at - 1]) && is_core_take(lines[*at]))
        .expect("two takes in one wake")
        - 1;
    let take = |line: &str| line[line.find(r#","tk":"#).unwrap()..].to_owned();
    let (a, b) = (take(lines[first]), take(lines[first + 1]));
    let text = broken(|at, line| {
        if at == first {
            Some(line.replace(&a, &b))
        } else if at == first + 1 {
            Some(line.replace(&b, &a))
        } else {
            None
        }
    });
    let replayed = replay_text(&text).expect("it loads");
    assert_ne!(replayed.judge.departures, Vec::<String>::new());
}

/// The Verbatim menu opened and closed, recorded on the rewrite.
static MENU: LazyLock<Folder> = LazyLock::new(|| sealed("gui/scenarios/verbatim_menu_exit"));

/// The replayed hook starts from the settings Core read, as Core's own
/// start does: with no Verbatim key set, the menu's gesture is not one.
/// The settings are a blob, so the test stores the changed bytes and names
/// their hash in Core's start in place of the recorded one.
#[test]
#[ignore = "needs the scenarios recorded in the current format; unskipped when they are recorded after the typed protocol's parts 2 and 3"]
fn the_hook_decides_by_the_recorded_settings() {
    let on = "caps_lock = true\ninsert = true\nnumpad_insert = true\n";
    let off = "caps_lock = false\ninsert = false\nnumpad_insert = false\n";
    let (recorded, settings) = MENU
        .logs
        .iter()
        .flat_map(|log| log.blobs.iter())
        .find_map(|(hash, bytes)| {
            let text = std::str::from_utf8(bytes).ok()?;
            text.contains(on)
                .then(|| (*hash, text.replacen(on, off, 1)))
        })
        .expect("the recording's settings set the Verbatim keys");
    let settings = settings.into_bytes();
    let changed = hash_of(&settings);
    let text = text_of(&MENU).replacen(&recorded.to_string(), &changed.to_string(), 1);
    let replayed = replay_of(&MENU, &text, &[settings]).expect("it loads");
    assert!(
        replayed
            .judge
            .misses
            .iter()
            .any(|miss| miss.contains("decided")),
        "{:?}",
        replayed.judge.misses
    );
}

/// The hook reads the window in front only where the live hook's gate
/// does: a key whose record names a window its view gave no reason to
/// read is a miss.
#[test]
#[ignore = "needs the scenarios recorded in the current format; unskipped when they are recorded after the typed protocol's parts 2 and 3"]
fn a_window_read_the_gate_does_not_make_is_a_miss() {
    let text = broken(|_, line| {
        (line.contains(r#""ky":{"seq":1,"#) && line.contains(r#""flags":16,"#)).then(|| {
            line.replace(
                r#""view":null,"window":null"#,
                r#""view":null,"window":4242"#,
            )
        })
    });
    let replayed = replay_text(&text).expect("it loads");
    assert!(
        replayed
            .judge
            .misses
            .iter()
            .any(|miss| miss.contains("where the gate does not")),
        "{:?}",
        replayed.judge.misses
    );
}
