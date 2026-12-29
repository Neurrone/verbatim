//! The tests of a run that say they did not run, as those that read a recording
//! still awaited do (`verbatim_test_temp::not_run`), which the test runners count
//! as passed: `ci`, `check` and `coverage` name them at their end.

use std::path::{Path, PathBuf};

use verbatim_test_temp::not_run::{LIST, listed};

/// Where the tests of a run list themselves.
fn list() -> PathBuf {
    crate::ci::logs_folder(crate::workspace_root()).join("tests-not-run.txt")
}

/// The variable that has a test's process list itself, for each command of a run
/// that runs tests.
pub fn variable() -> (&'static str, PathBuf) {
    (LIST, list())
}

/// Empties the list, as a run starts.
pub fn start() -> std::io::Result<()> {
    let list = list();
    if let Some(folder) = list.parent() {
        std::fs::create_dir_all(folder)?;
    }
    std::fs::write(list, "")
}

/// Prints the tests that did not run, for the run that `command` names, and gives
/// what its last line says of them: nothing where all ran.
pub fn finish(command: &str) -> String {
    let (lines, said) = told(&list());
    for line in lines {
        println!("xtask {command}: {line}");
    }
    said
}

/// What [`finish`] prints of `list`, and gives.
fn told(list: &Path) -> (Vec<String>, String) {
    let tests = match listed(list) {
        Ok(tests) => tests,
        Err(error) => {
            let said = format!("; which tests did not run is unknown: {error}");
            return (Vec::new(), said);
        }
    };
    let said = match tests.len() {
        0 => String::new(),
        1 => "; 1 test did not run".to_owned(),
        count => format!("; {count} tests did not run"),
    };
    let lines = tests.iter().map(|test| format!("not run: {test}"));
    (lines.collect(), said)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A run whose tests all ran says nothing, and another names each that did
    /// not, with their number for its last line.
    #[test]
    fn the_tests_that_did_not_run_are_named_and_counted() {
        let folder = verbatim_test_temp::TempFolder::new("xtask-not-run");
        let list = folder.path().join("list.txt");
        assert_eq!(told(&list), (Vec::new(), String::new()));
        std::fs::write(&list, "a one: why\nb two: why\n").expect("write the list");
        let lines = ["not run: a one: why", "not run: b two: why"].map(str::to_owned);
        let said = "; 2 tests did not run".to_owned();
        assert_eq!(told(&list), (lines.to_vec(), said));
    }
}
