//! What a recording holds for debugging leaves the program's exit code as it is.

use std::process::Command;

use verbatim_scenario_replay::keep::committed;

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
