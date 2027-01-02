//! What the program says of a recording as it ends, by its exit code.

use std::process::Command;

use verbatim_test_temp::TempFolder;

use super::idle::idle;

/// A recording that replays the same ends the program well, though its Core never took
/// its start and so was restored nowhere, and one whose log lost lines does not. That
/// neither holds the guardian's log is said, and fails neither.
#[test]
fn a_recording_that_fails_ends_the_program_as_failed() {
    for lost in [false, true] {
        let folder = TempFolder::new("program");
        let replayed = Command::new(env!("CARGO_BIN_EXE_verbatim-scenario-replay"))
            .arg("--checks")
            .arg(idle(folder.path(), lost))
            .output()
            .expect("the replay runs");
        let said = String::from_utf8(replayed.stdout).expect("its text");
        assert_eq!(said.contains("its log lost 1 lines"), lost, "{said}");
        let not_whole = "The recording is not whole: it holds no log of guardian\n";
        assert!(said.replace('\r', "").contains(not_whole), "{said}");
        assert_eq!(replayed.status.success(), !lost, "{said}");
    }
}
