//! The hook's tables of keys: the ones the replayed Core gives, against the
//! recorded ones, and each key by the table its line names.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::num::NonZeroU64;
use std::rc::Rc;

use verbatim_core::commands::hook_rules;
use verbatim_core::{Effect, Input, Reducer, ReducerStart};
use verbatim_core_shell_logic::checkpoint::{ShellFacts, root_state};
use verbatim_core_shell_logic::outside::Outside as _;
use verbatim_core_shell_logic::recording::Recording;
use verbatim_core_shell_logic::serve::{Shell as _, Steps as _};
use verbatim_core_shell_logic::start::Ignored;
use verbatim_input::{GestureMap, HookRules, HookTable, KeyUse, TableGeneration};
use verbatim_model::CoreReading;
use verbatim_protocol::peer::Time;
use verbatim_recording::line::{Json, Kind};
use verbatim_recording::memory::Memory;
use verbatim_recording::recorder::testing::TestLines as _;
use verbatim_recording::recorder::{
    Carrier, Checkpoints, KeyLines as _, Parts as _, Recorder, Window, carrier,
};
use verbatim_windows_calls::api::route::Route;

use super::Core;
use super::Started;
use super::stop_tests::{CORE, first_table, running_from, running_in, with_no_file};
use crate::judge::{Judge, Note};
use crate::keys::tests::insert;
use verbatim_core_shell_logic::start::KeysStart;
use verbatim_settings::Loaded;

const MENU: &str = "kb:v+verbatim";

/// Core's rules but for the menu's gesture, as before Core had its command.
fn without_menu() -> HookRules {
    let HookRules { config, gestures } = hook_rules(&verbatim_settings::Settings::default());
    let kept = gestures
        .iter()
        .filter(|(gesture, _)| gesture.as_str() != MENU);
    let gestures = kept.map(|(gesture, key_use)| (gesture.clone(), key_use));
    HookRules {
        config,
        gestures: gestures.collect(),
    }
}

/// Writes the line of a table of `rules`, as Core's shell does.
fn table(recorder: &'static Recorder, generation: TableGeneration, rules: HookRules) {
    let table = HookTable { generation, rules };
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
    then: Option<HookRules>,
) -> (Core, Rc<RefCell<Judge>>) {
    let (mut core, judge) = running_from(true, write);
    if let Some(rules) = then {
        let effect = Effect::KeyTable(Box::new(rules));
        let mut inline = Vec::new();
        let applied = core.shell.apply(effect, Time(0), &core.turns, &mut inline);
        assert!(applied.is_ok() && inline.is_empty());
    }
    (decide_keys(core), judge)
}

/// `core`, every recorded key decided.
fn decide_keys(mut core: Core) -> Core {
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
    core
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

/// A recorded table that lacks a field of the configuration, or all of it, or has one
/// of another value, replays with no miss and a note that names each such field, while
/// no key is decided otherwise.
#[test]
fn a_recorded_configuration_that_differs_is_a_note_naming_it() {
    const ENTER: &str = "interrupt_for_enter";
    let settings = verbatim_settings::Settings::default();
    let table = HookTable::first(hook_rules(&settings));
    let whole = serde_json::json!({ "HookTable": table });
    // Each field of it, with the value this build has.
    let fields = whole["HookTable"]["config"].as_object().unwrap().iter();
    let fields = fields.map(|(name, now)| format!("config {name} not recorded, now {now}"));
    let unrecorded = fields.collect::<Vec<_>>().join("; ");
    let edited = |edit: fn(&mut serde_json::Map<String, serde_json::Value>)| {
        let mut line = whole.clone();
        edit(line["HookTable"].as_object_mut().unwrap());
        line
    };
    for (line, says) in [
        (
            edited(|table| table["config"][ENTER] = false.into()),
            "config interrupt_for_enter changed, false to true",
        ),
        (
            edited(|table| drop(table["config"].as_object_mut().unwrap().remove(ENTER))),
            "config interrupt_for_enter not recorded, now true",
        ),
        (
            edited(|table| table["config"]["gone"] = 1.into()),
            "config gone removed, 1",
        ),
        (edited(|table| drop(table.remove("config"))), &unrecorded),
    ] {
        let write = |recorder: &'static Recorder| {
            recorder.send(Route::CoreToHook, line);
            insert_and_v(recorder, 1, true);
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
        let whole = format!("differs from the recorded one: {says}");
        assert!(note.ends_with(&whole), "{note}");
    }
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

/// A Core restored from a root part written after a second table numbers its next one
/// third, as the recorded one was.
#[test]
fn a_core_restored_after_a_second_table_numbers_its_next_one_third() {
    let second = TableGeneration::FIRST.next();
    let mut quiet = Reducer::new(Time(1_000), ReducerStart::of_test());
    let _effects = quiet.step(Input::Time, Time(1_000));
    let saved = quiet.saved().unwrap().unwrap();
    let facts = ShellFacts::<(), (), ()> {
        recording: Recording::Off,
        ignored: Ignored::none(),
        renderer: verbatim_speech::Renderer::builtin(),
    };
    let state = root_state(&saved, Vec::new(), &facts, second).unwrap();
    let write = |recorder: &'static Recorder| {
        first_table(recorder);
        let due = loop {
            match Carrier::<carrier::Part>::of(recorder).due() {
                Checkpoints::Counting(_) => recorder.clock(1),
                Checkpoints::Due(due) => break due,
                Checkpoints::Never => panic!("no part will be due"),
            }
        };
        due.write(state, Vec::new()).unwrap();
        table(recorder, second.next(), without_menu());
    };
    let window = Window::Bytes(NonZeroU64::new(1 << 10).unwrap());
    let memory = Memory::windowed(CORE, window).unwrap();
    let (mut core, judge) = running_in(&memory, with_no_file(), true, write);
    let root = {
        let world = core.world().borrow();
        let mut lines = world.process().lines.iter();
        lines.position(|line| matches!(line.kind, Kind::Checkpoint(_)))
    };
    core.restore_at(root.unwrap());
    assert_eq!(core.shell.table_generation(), second);
    let effect = Effect::KeyTable(Box::new(without_menu()));
    let applied = core
        .shell
        .apply(effect, Time(0), &core.turns, &mut Vec::new());
    assert!(applied.is_ok());
    assert_eq!(core.shell.table_generation(), second.next());
    assert!(judge.borrow().misses.is_empty(), "{judge:?}");
}

/// An empty table is noted with every gesture of the recorded one as removed.
#[test]
fn an_empty_table_is_noted_as_every_gesture_removed() {
    let line = |gestures| {
        let table = HookTable::first(HookRules::of_test(gestures));
        serde_json::json!({ "HookTable": table }).to_string()
    };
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

/// The hook decides by the settings Core read at its start: with Caps Lock the only
/// Verbatim key, Insert reaches the application, and a recording by which it was
/// swallowed departs.
#[test]
fn a_key_is_decided_by_the_recorded_settings() {
    let file = b"[verbatim_keys]\ncaps_lock = true\ninsert = false\nnumpad_insert = false\n";
    let begins = || Loaded::of(std::path::Path::new(""), Ok(file.to_vec())).begins();
    let decided = |decided: serde_json::Value| {
        let write = |recorder: &'static Recorder| {
            let start = Carrier::<carrier::Start>::of(recorder);
            let _ = KeysStart::new(begins().settings()).tell(&start);
            let press = insert(1, CoreReading::Waiting, &decided);
            Carrier::<carrier::Keys>::of(recorder).key(|| Ok(press));
        };
        let started = Started {
            begins: begins(),
            ..with_no_file()
        };
        let memory = Memory::start(CORE).unwrap();
        let (core, judge) = running_in(&memory, started, true, write);
        decide_keys(core);
        judge.borrow().clone()
    };
    let passed = decided(serde_json::json!({"decision": "pass", "act": "reaches"}));
    assert_eq!(passed, Judge::default());
    let swallowed = decided(serde_json::json!({"decision": "swallow", "act": "swallowed"}));
    assert!(
        matches!(swallowed.misses.as_slice(), [miss] if miss.contains("decided otherwise")),
        "{swallowed:?}"
    );
}
