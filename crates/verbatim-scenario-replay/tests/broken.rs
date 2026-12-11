//! Each of the replay's checks, shown failing on a copy of a committed
//! recording broken in the test (`docs/design/recording.md`, "The replay
//! build's tables"), and holding on the recording as it was made.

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
use verbatim_scenario_replay::report::{Verdict, verdict};
use verbatim_scenario_replay::{Replayed, replay};

/// mockapp's UI Automation dialog, recorded on the rewrite: its sealed
/// database, loaded once.
static SEALED: LazyLock<Folder> = LazyLock::new(|| {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(
        "../verbatim-core-rewrite/src/features/focus/scenarios/mockapp_dialog/recording.sqlite",
    );
    verbatim_recording_db::load(&path).expect("the committed recording loads")
});

/// The recording as lines of text, its header first, so that a test breaks
/// a line as it would read it.
static RECORDING: LazyLock<String> = LazyLock::new(|| {
    let mut text = header_text(&SEALED.logs[0].header).expect("the header");
    for log in &SEALED.logs {
        for numbered in &log.lines {
            text.push_str(&numbered.line.text().expect("a line"));
        }
    }
    text
});

/// Replays `text`, the recording's lines as [`RECORDING`] gives them, each
/// log loaded by the loader's rules, its blobs the database's.
fn replay_text(text: &str) -> Result<Replayed, String> {
    let blobs: BTreeMap<Hash, Vec<u8>> = SEALED
        .logs
        .iter()
        .flat_map(|log| log.blobs.iter())
        .map(|(hash, bytes)| (*hash, bytes.to_vec()))
        .collect();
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
        .map(|(id, lines)| load_sealed_log(id, header.clone(), lines, &blobs))
        .collect::<Result<_, _>>()
        .map_err(|error| error.to_string())?;
    replay(Folder { logs }).map_err(|error| error.to_string())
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
/// departure.
#[test]
fn the_recording_as_made_replays_exactly() {
    let replayed = replay_text(&RECORDING).expect("it loads");
    assert_eq!(verdict(&replayed), Verdict::Same);
    assert_eq!(replayed.judge.departures, Vec::<String>::new());
}

/// An answer changed, a button's name read as another, changes what Core
/// says.
#[test]
fn a_changed_answer_fails_on_speech() {
    let text = broken(|_, line| {
        line.contains(r#""str":"Cancel""#)
            .then(|| line.replace(r#""str":"Cancel""#, r#""str":"Abort""#))
    });
    let replayed = replay_text(&text).expect("it loads");
    let Verdict::Differs(differs) = verdict(&replayed) else {
        panic!("a changed answer replays the same");
    };
    assert!(differs.contains(r#""Label":"Abort""#), "{differs}");
}

/// A call made with arguments the recording never saw is a miss.
#[test]
fn a_call_the_recording_lacks_is_a_miss() {
    let text = broken(|_, line| {
        (line.contains(r#""call":{"kind":"window class""#) && line.contains(r#""p":"core"#))
            .then(|| line.replace(r#""kind":"window class""#, r#""kind":"window klass""#))
    });
    let replayed = replay_text(&text).expect("it loads");
    assert!(
        replayed
            .judge
            .misses
            .iter()
            .any(|miss| miss.contains("window class")),
        "{:?}",
        replayed.judge.misses
    );
    assert!(matches!(verdict(&replayed), Verdict::Differs(_)));
}

/// A line dropped shifts every later line's number, so the recording no
/// longer loads.
#[test]
fn a_dropped_line_fails_to_load() {
    let dropped = RECORDING
        .split('\n')
        .position(|line| line.contains(r#""p":"outpost"#) && line.contains(r#""a":"#))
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
fn items_out_of_order_depart() {
    let lines: Vec<&str> = RECORDING.split('\n').collect();
    let is_core_take = |line: &str| line.contains(r#""p":"core"#) && line.contains(r#","take":"#);
    let first = (1..lines.len())
        .find(|at| is_core_take(lines[*at - 1]) && is_core_take(lines[*at]))
        .expect("two takes in one wake")
        - 1;
    let take = |line: &str| line[line.find(r#","take":"#).unwrap()..].to_owned();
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
const MENU: &str = include_str!(
    "../../verbatim-core-rewrite/src/features/gui/scenarios/verbatim_menu_exit/recording.jsonl"
);

/// `text` as its bytes are written in a raw answer.
fn hex(text: &str) -> String {
    use std::fmt::Write as _;
    text.bytes().fold(String::new(), |mut hex, byte| {
        let _ = write!(hex, "{byte:02x}");
        hex
    })
}

/// The replayed hook starts from the settings Core read, as Core's own
/// start does: with no Verbatim key set, the menu's gesture is not one.
#[test]
fn the_hook_decides_by_the_recorded_settings() {
    let on = hex("caps_lock = true\ninsert = true\nnumpad_insert = true\n");
    let off = hex("caps_lock = false\ninsert = false\nnumpad_insert = false\n");
    assert!(
        MENU.contains(&on),
        "the recording's settings set the Verbatim keys"
    );
    let text = MENU.replacen(&on, &off, 1);
    let replayed = replay_text(&text).expect("it loads");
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
fn a_window_read_the_gate_does_not_make_is_a_miss() {
    let text = broken(|_, line| {
        (line.contains(r#""key":{"seq":1,"#) && line.contains(r#""flags":16,"#)).then(|| {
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
