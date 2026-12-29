//! A test that cannot run yet. Neither libtest nor cargo-nextest lets a test say
//! so as it runs: one that returns early is counted as passed. It says so here,
//! and `cargo xtask check`, `ci` and `coverage` name it as not run at their end.

use std::io::Write as _;
use std::path::Path;

/// The environment variable that names the file [`not_run`] adds a line to.
pub const LIST: &str = "VERBATIM_TESTS_NOT_RUN";

/// Says that the test on this thread did not run, and `why`: on standard error,
/// and in the file [`LIST`] names, if it names one. The test then returns.
///
/// # Panics
///
/// When the test has no name, or its line cannot be written.
pub fn not_run(why: &str) {
    // cargo-nextest names the test; libtest alone names the thread for it.
    let given = |name| std::env::var(name).ok();
    let binary = given("NEXTEST_BINARY_ID").or_else(|| {
        let program = std::env::current_exe().ok()?;
        let stem = program.file_stem()?.to_string_lossy().into_owned();
        // Cargo ends its name with a hash.
        Some(
            stem.rsplit_once('-')
                .map_or(stem.clone(), |(name, _)| name.to_owned()),
        )
    });
    let thread = std::thread::current();
    let test = given("NEXTEST_TEST_NAME").or_else(|| thread.name().map(str::to_owned));
    let name = [binary, test].map(|name| name.expect("the test's name"));
    let line = line(&name.join(" "), why);
    eprint!("not run: {line}");
    if let Some(list) = std::env::var_os(LIST) {
        add(Path::new(&list), &line);
    }
}

/// The line of the test `name`.
fn line(name: &str, why: &str) -> String {
    format!("{name}: {why}\n")
}

/// Adds `line` to `list` in one write, since other tests add theirs meanwhile.
fn add(list: &Path, line: &str) {
    let file = std::fs::File::options()
        .append(true)
        .create(true)
        .open(list);
    let added = file.and_then(|mut file| file.write_all(line.as_bytes()));
    added.expect("the list of the tests that did not run");
}

/// The lines of `list`, one a test, in order; none where no test wrote it.
///
/// # Errors
///
/// When it is there and does not read.
pub fn listed(list: &Path) -> std::io::Result<Vec<String>> {
    let text = match std::fs::read_to_string(list) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
        text => text?,
    };
    // A test that wants two recordings may say so twice.
    let mut tests = std::collections::BTreeMap::new();
    for line in text.lines() {
        let name = line.split_once(": ").map_or(line, |(name, _)| name);
        tests.entry(name).or_insert(line);
    }
    Ok(tests.into_values().map(str::to_owned).collect())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each test is listed once, whatever it says twice, and a list that no test
    /// wrote is empty.
    #[test]
    fn each_test_that_did_not_run_is_listed_once() {
        let folder = crate::TempFolder::new("not-run");
        let list = folder.path().join("list.txt");
        assert_eq!(listed(&list).unwrap(), Vec::<String>::new());
        for (name, why) in [("b tests::two", "x: y"), ("a one", "x"), ("a one", "z")] {
            add(&list, &line(name, why));
        }
        assert_eq!(listed(&list).unwrap(), ["a one: x", "b tests::two: x: y"]);
    }
}
