//! Which of the keys Core never took it lost, and which still waited.

use std::collections::BTreeMap;

use verbatim_core_shell_logic::act::OwnAct;
use verbatim_input::ToHook;
use verbatim_model::CoreReading;
use verbatim_recording::line::Kind;
use verbatim_recording::recorder::testing::TestLines as _;
use verbatim_recording::recorder::{Carrier, KeyLines as _, Recorder, carrier};
use verbatim_windows_calls::api::route::Route;

use crate::core::stop_tests::running_to;
use crate::judge::Note;
use crate::keys::tests::insert;

/// Writes the line of a press numbered `seq`, which the hook received at
/// `arrived` and gave Core.
fn key(recorder: &'static Recorder, seq: u64, arrived: u64) {
    let swallowed = serde_json::json!({"decision": "swallow", "act": "swallowed"});
    let mut record = insert(seq, CoreReading::Waiting, &swallowed);
    record.arrived = arrived;
    Carrier::<carrier::Keys>::of(recorder).key(|| Ok(record));
}

/// Core takes an item that another thread posts now.
fn takes_an_item(recorder: &'static Recorder) {
    let posts = || recorder.send(Route::CoreInbox, "RecordingBegun");
    recorder.take(std::thread::spawn(posts).join().unwrap());
}

/// What is missed and what is noted of the keys left, of a Core whose log holds
/// what `write` wrote, in which it took no key.
fn left(write: impl FnOnce(&'static Recorder) + Send) -> (Vec<String>, Vec<String>) {
    let (mut core, judge) = running_to(false, write);
    let keys: Vec<usize> = {
        let world = core.world().borrow();
        let lines = world.process().lines.iter().enumerate();
        let keys = lines.filter(|(_, line)| matches!(line.kind, Kind::Key(_)));
        keys.map(|(place, _)| place).collect()
    };
    for place in keys {
        core.woken(place, &mut BTreeMap::new(), &mut BTreeMap::new());
    }
    core.keys_left();
    let judge = judge.borrow();
    assert!(judge.departures.is_empty(), "{judge:?}");
    let notes = judge.notes.iter().map(|note| {
        assert!(matches!(note, Note::Untaken(..)), "{note}");
        note.to_string()
    });
    (judge.misses.clone(), notes.collect())
}

/// A key the hook had posted before an item that Core took is a miss: the next key
/// says it had. The last one, of which nothing says so, is a note.
#[test]
fn a_key_core_passed_over_is_a_miss_and_the_last_a_note() {
    let (misses, notes) = left(|recorder| {
        key(recorder, 1, 1);
        key(recorder, 2, 2);
        takes_an_item(recorder);
    });
    assert!(
        matches!(misses.as_slice(), [miss] if miss.contains("key 1") && miss.contains("never taken")),
        "{misses:?}"
    );
    assert!(
        matches!(notes.as_slice(), [note] if note.contains("key 2") && note.contains("not taken as its log ended")),
        "{notes:?}"
    );
}

/// Keys that Core took nothing after still waited as it ended.
#[test]
fn keys_core_took_nothing_after_are_notes() {
    let (misses, notes) = left(|recorder| {
        takes_an_item(recorder);
        // Received after the item was posted.
        key(recorder, 1, u64::MAX - 1);
        key(recorder, 2, u64::MAX);
    });
    assert_eq!(misses, Vec::<String>::new());
    assert_eq!(notes.len(), 2, "{notes:?}");
}

/// The last key was posted before the hook ended, so where Core took an item posted
/// after it had stopped the hook, and the key not, it lost the key: a miss, as Core
/// takes a key it drops as it leaves too (`tests/integration/exit_keys.rs` holds one).
/// It is a note where that item came before.
#[test]
fn the_last_key_is_judged_by_the_hooks_stop() {
    let stops = |recorder: &'static Recorder| {
        let _ = recorder.send(Route::CoreToHook, OwnAct::Hook(ToHook::StopKeys));
        recorder.clock(1);
    };
    let (misses, notes) = left(|recorder| {
        stops(recorder);
        key(recorder, 1, 1);
        takes_an_item(recorder);
    });
    assert_eq!((misses.len(), notes.len()), (1, 0), "{misses:?} {notes:?}");
    let (misses, notes) = left(|recorder| {
        takes_an_item(recorder);
        stops(recorder);
        key(recorder, 1, 1);
    });
    assert_eq!((misses.len(), notes.len()), (0, 1), "{misses:?} {notes:?}");
}
