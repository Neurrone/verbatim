//! The hook's tables of keys: the ones the replayed Core gives, against the
//! recorded ones, and each key by the table its line names.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::rc::Rc;

use verbatim_core_rewrite::Effect;
use verbatim_core_rewrite::commands::hook_gestures;
use verbatim_core_shell_logic::serve::Shell as _;
use verbatim_input::{GestureMap, HookTable, KeyUse, TableGeneration};
use verbatim_model::CoreReading;
use verbatim_protocol::peer::Time;
use verbatim_recording::line::{Json, Kind};
use verbatim_recording::recorder::testing::TestLines as _;
use verbatim_recording::recorder::{Carrier, KeyLines as _, Recorder, carrier};
use verbatim_windows_calls::api::route::Route;

use super::Core;
use super::stop_tests::{first_table, running_from};
use crate::judge::{Judge, Note};
use crate::keys::tests::insert;

const MENU: &str = "kb:v+verbatim";

/// Core's gestures but the menu's, as before Core had its command.
fn without_menu() -> GestureMap {
    let gestures = hook_gestures(&verbatim_config::Settings::default());
    let kept = gestures
        .iter()
        .filter(|(gesture, _)| gesture.as_str() != MENU);
    kept.map(|(gesture, key_use)| (gesture.clone(), key_use))
        .collect()
}

/// Writes the line of a table of `gestures`, as Core's shell does.
fn table(recorder: &'static Recorder, generation: TableGeneration, gestures: GestureMap) {
    let table = HookTable {
        generation,
        gestures,
    };
    recorder.send(Route::CoreToHook, serde_json::json!({ "HookTable": table }));
}

/// Insert's press, then V's, decided with table `generation`: swallowed for
/// the menu, or passed.
fn insert_and_v(recorder: &'static Recorder, generation: u32, swallowed: bool) {
    let keys = Carrier::<carrier::Keys>::of(recorder);
    let modifier = serde_json::json!({"decision": "swallow", "act": "swallowed"});
    let v = if swallowed {
        serde_json::json!({"decision": "swallow", "act": "gesture"})
    } else {
        serde_json::json!({"decision": "pass", "act": "reaches"})
    };
    for (seq, (vk, flags), decided) in [(1, (0x2D, 1), modifier), (2, (0x56, 0), v)] {
        let mut record = insert(seq, CoreReading::Waiting, &decided);
        (record.vk, record.flags) = (vk, flags);
        let mut read: serde_json::Value = serde_json::from_str(record.read.text()).unwrap();
        read["table"] = generation.into();
        record.read = Json::of(&read).unwrap();
        keys.key(|| Ok(record));
    }
}

/// Core over the lines `write` wrote on its thread, which went on, once `then`
/// is applied and every recorded key decided.
fn replayed(
    write: impl FnOnce(&'static Recorder) + Send,
    then: Option<GestureMap>,
) -> (Core, Rc<RefCell<Judge>>) {
    let (mut core, judge) = running_from(true, write);
    if let Some(gestures) = then {
        let effect = Effect::KeyTable(gestures);
        let mut inline = Vec::new();
        let applied = core
            .shell
            .apply(effect, Time(0), None, &core.turns, &mut inline);
        assert!(applied.is_ok() && inline.is_empty());
    }
    let keys: Vec<usize> = {
        let world = core.world().borrow();
        let lines = world.process().lines.iter().enumerate();
        lines
            .filter(|(_, line)| matches!(line.kind, Kind::Key(_)))
            .map(|(place, _)| place)
            .collect()
    };
    for place in keys {
        core.woken(place, &mut BTreeMap::new(), &mut BTreeMap::new());
    }
    (core, judge)
}

/// A recording made before Core had a command replays with no miss, noting the
/// command's gesture, while it never presses the command's key.
#[test]
fn a_recording_from_before_a_command_replays_with_a_note_naming_it() {
    let write = |recorder| {
        table(recorder, TableGeneration::FIRST, without_menu());
        let keys = Carrier::<carrier::Keys>::of(recorder);
        let decided = serde_json::json!({"decision": "swallow", "act": "swallowed"});
        keys.key(|| Ok(insert(1, CoreReading::Waiting, &decided)));
    };
    let (_core, judge) = replayed(write, None);
    let judge = judge.borrow();
    assert!(
        judge.misses.is_empty() && judge.departures.is_empty(),
        "{judge:?}"
    );
    let [note @ Note::Table(..)] = judge.notes.as_slice() else {
        panic!("one table's note: {judge:?}");
    };
    let note = note.to_string();
    let named = "table 1 of the hook's keys differs from the recorded one: \
                 kb:v+verbatim added, swallowed, for Gui(ShowGui)";
    assert!(note.ends_with(named), "{note}");
}

/// The same recording fails where it presses the key of the command it lacks,
/// and the miss names the key with its use then and now.
#[test]
fn a_recording_from_before_a_command_fails_where_it_presses_its_key() {
    let write = |recorder| {
        table(recorder, TableGeneration::FIRST, without_menu());
        insert_and_v(recorder, 1, false);
    };
    let (_core, judge) = replayed(write, None);
    let judge = judge.borrow();
    let [miss] = judge.misses.as_slice() else {
        panic!("one miss: {judge:?}");
    };
    assert!(
        miss.contains("a key decided otherwise: kb:v+verbatim: "),
        "{miss}"
    );
    assert!(
        miss.ends_with("in table 1 it has swallowed, recorded no use"),
        "{miss}"
    );
}

/// Each key is decided by the table its line names, though a later one's line
/// comes first; and one naming a table Core never gave is a miss.
#[test]
fn a_key_is_decided_by_the_table_its_line_names() {
    let second = TableGeneration::FIRST.next();
    for (generation, swallowed, misses) in
        [(1, true, 0), (2, false, 0), (1, false, 1), (3, true, 2)]
    {
        let write = move |recorder| {
            first_table(recorder);
            table(recorder, second, without_menu());
            insert_and_v(recorder, generation, swallowed);
        };
        let (_core, judge) = replayed(write, Some(without_menu()));
        let judge = judge.borrow();
        assert_eq!(judge.misses.len(), misses, "table {generation}: {judge:?}");
        assert!(
            judge.departures.is_empty() && judge.notes.is_empty(),
            "{judge:?}"
        );
        let unknown = judge.misses.iter().filter(|miss| miss.contains("table 3"));
        assert_eq!(unknown.count(), if generation == 3 { 2 } else { 0 });
    }
}

/// A table Core gives the hook that the recording lacks is a miss, whatever its
/// next line is, the hook's view among them, and so is a recorded one Core does
/// not give, or one of another generation.
#[test]
fn a_table_on_one_side_alone_is_a_miss() {
    let second = TableGeneration::FIRST.next();
    let view = |recorder: &'static Recorder| {
        recorder.send(Route::CoreToHook, serde_json::json!({ "HookView": null }));
    };
    let missed = |judge: &Rc<RefCell<Judge>>, what: &str| {
        let judge = judge.borrow();
        assert_eq!(judge.misses.len(), 1, "{what}: {judge:?}");
    };
    let (_core, judge) = replayed(|_| {}, None);
    missed(&judge, "no first table");
    let (_core, judge) = replayed(view, None);
    missed(&judge, "a view for the first table");
    let (_core, judge) = replayed(first_table, Some(without_menu()));
    missed(&judge, "no second table");
    let other = |recorder| {
        first_table(recorder);
        table(recorder, second.next(), without_menu());
    };
    let (_core, judge) = replayed(other, Some(without_menu()));
    missed(&judge, "another generation");
    let more = |recorder| {
        first_table(recorder);
        table(recorder, second, without_menu());
    };
    let (core, judge) = replayed(more, None);
    core.world().borrow_mut().every_line_used();
    missed(&judge, "a table Core does not give");
}

/// An empty table is noted with every gesture of the recorded one as removed.
#[test]
fn an_empty_table_is_noted_as_every_gesture_removed() {
    let line =
        |gestures| serde_json::json!({ "HookTable": HookTable::first(gestures) }).to_string();
    let recorded = GestureMap::of(&[("kb:a", KeyUse::Held), ("kb:b", KeyUse::Swallowed)]);
    let compared = crate::tables::compared(&line(GestureMap::of(&[])), &line(recorded));
    let crate::tables::Other::Table(differs) = compared else {
        panic!("two tables of one generation");
    };
    let said = differs.to_string();
    assert!(
        said.ends_with(": kb:a removed, held; kb:b removed, swallowed"),
        "{said}"
    );
}
