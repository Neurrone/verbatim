//! The running keyboard hook, given a table as Core's step gives one. It sends a key
//! as the user's keyboard does, whose every transition the hook swallows, so no window
//! of the desktop sees one.

use std::time::Duration;

use verbatim_control::send_keys::{inject_transition, parse_key};
use verbatim_core_rewrite::commands::hook_rules;
use verbatim_input::GestureMap;
use verbatim_recording::memory::Memory;

use super::*;
use crate::harness::Keyboard;
use crate::windows::System;

/// A key held while Core gives the hook another table is decided by it from its next
/// transition on: Insert goes down by the first, and is repeated and let go by the
/// second, whose number their lines name.
#[test]
fn a_running_hook_decides_its_next_key_with_the_table_a_step_gives_it() {
    let memory = super::control_tests::memory();
    let (mut shell, _menu_loop) = super::control_tests::attached(ShellStart {
        recorder: memory.recorder,
        keyboard: Keyboard::Hooked,
        ..ShellStart::of_test()
    });
    let insert = parse_key("insert").unwrap();
    let decided = |shell: &mut CoreShell<System, Attached>, up: bool, count: usize| {
        inject_transition(insert, up, None).unwrap();
        let bound = crate::tests::instant() + Duration::from_secs(5);
        loop {
            shell.devices.drain_keys();
            let keys = inserts(&memory);
            if keys.len() == count {
                return keys;
            }
            assert!(crate::tests::instant() < bound, "of {count}: {keys:?}");
            std::thread::yield_now();
        }
    };
    decided(&mut shell, false, 1);

    let mut rules = hook_rules(&verbatim_config::Settings::default());
    rules.gestures = GestureMap::of(&[]);
    let table = verbatim_core_rewrite::Effect::KeyTable(Box::new(rules));
    let applied = crate::tests::started(shell.recorder, |turn| {
        let now = crate::tests::now();
        verbatim_core_shell_logic::effects::apply(&mut shell, table, now, &turn, &mut Vec::new())
    });
    assert!(applied.is_ok());

    decided(&mut shell, false, 2);
    let keys = decided(&mut shell, true, 3);
    assert_eq!(
        keys,
        [1, 2, 2].map(|table| ("swallow".to_owned(), table)),
        "each decision and its table"
    );
}

/// What the lines of `memory` say was decided of Insert, and with which table.
fn inserts(memory: &Memory) -> Vec<(String, u64)> {
    let written = memory.written().unwrap().into_iter();
    let lines = written.filter(|(kind, _)| *kind == "key");
    let lines = lines.map(|(_, text)| serde_json::from_str::<serde_json::Value>(&text).unwrap());
    let inserts = lines.filter(|line| line["vk"] == 0x2D);
    inserts
        .map(|line| {
            let decision = line["decision"]["decision"].as_str().unwrap();
            let table = line["read"]["table"].as_u64().unwrap();
            (decision.to_owned(), table)
        })
        .collect()
}
