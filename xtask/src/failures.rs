//! What a failed step's output names: the tests that failed, under
//! cargo-nextest or libtest, or else the first compiler or rustfmt error
//! with its file and line. `ci` and `check` print it for a failed step
//! (`run_steps` in `xtask/src/ci.rs`), and for every nextest step the tests
//! that took longest ([`slowest_tests`]); `cargo xtask flaky` reads the
//! failed tests of a GitHub Actions run with this module (`xtask/src/flaky.rs`).

use std::collections::BTreeSet;

/// Whether `status`, which cargo-nextest gives a test at the start of its line
/// (`FAIL [   0.004s] (12/300) <binary> <test>`), says that it did not pass.
///
/// These are all the statuses of cargo-nextest 0.9.151, the version
/// `.config/nextest.toml` pins (`status_str`, `short_status_str` and
/// `write_status_line_prefix` in its
/// `nextest-runner/src/reporter/displayer/imp.rs`), but for a setup script's,
/// of which the workspace has none.
fn is_failure(status: &str) -> bool {
    // A retry's words are shorter, and a signal's name among them loses its
    // `SIG`, so there every word but the one a passed try has is a failure.
    if let Some((_, word)) = status
        .strip_prefix("TRY ")
        .and_then(|counted| counted.split_once(' '))
    {
        return word != "PASS";
    }
    matches!(
        status,
        "FAIL" | "FAIL + LEAK" | "XFAIL" | "LEAK-FAIL" | "TIMEOUT" | "ABORT"
    ) || status.starts_with("SIG")
        || status.starts_with("ABORT SIG ")
        // Passed on a retry, where that is set to fail.
        || status.starts_with("FLKY-FL ")
}

/// A test a run reports as failed.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum FailedTest {
    /// cargo-nextest's: its test binary, such as `verbatim-agent` or
    /// `mockapp::remote_ops`, and the test's name within it.
    Nextest { binary: String, test: String },
    /// libtest's, under `cargo test`, by the one name it gives.
    Libtest(String),
}

impl std::fmt::Display for FailedTest {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Nextest { binary, test } => write!(f, "{binary} {test}"),
            Self::Libtest(name) => f.write_str(name),
        }
    }
}

/// `line` with its terminal colour codes taken out: the escape character's
/// own, and the `^[` GitHub's logs write in its place.
pub(crate) fn plain(line: &str) -> String {
    let mut out = String::with_capacity(line.len());
    let mut rest = line;
    while !rest.is_empty() {
        let start = if rest.starts_with('\u{1b}') {
            Some(1)
        } else if rest.starts_with("^[") {
            Some(2)
        } else {
            None
        };
        if let Some(skip) = start
            && rest[skip..].starts_with('[')
        {
            let code = &rest[skip + 1..];
            let digits = code
                .find(|c: char| !(c.is_ascii_digit() || c == ';'))
                .unwrap_or(code.len());
            if code[digits..].starts_with(['m', 'K']) {
                rest = &code[digits + 1..];
                continue;
            }
        }
        let mut chars = rest.chars();
        if let Some(c) = chars.next() {
            out.push(c);
        }
        rest = chars.as_str();
    }
    out
}

/// Every test `text`, a test run's output with its colour codes taken out,
/// names as failed, each once, in the order first named: a cargo-nextest
/// failure from its status line, and a libtest one from its closing
/// `failures:` list.
pub(crate) fn failed_tests(text: &str) -> Vec<FailedTest> {
    let mut failed: Vec<FailedTest> = Vec::new();
    let mut add = |name: FailedTest| {
        if !failed.contains(&name) {
            failed.push(name);
        }
    };
    let lines: Vec<&str> = text.lines().collect();
    let mut at = 0;
    while at < lines.len() {
        let line = lines[at];
        if let Some(name) = nextest_failure(line) {
            add(name);
        } else if line == "failures:" {
            // libtest prints two `failures:` blocks: the first holds each
            // test's output under a `---- <name> ----` line, after a blank
            // line; the second lists the names, four spaces in, up to a
            // blank line.
            let names = lines[at + 1..]
                .iter()
                .take_while(|next| next.starts_with("    ") && !next.trim().is_empty());
            for name in names {
                add(FailedTest::Libtest(name.trim().to_owned()));
                at += 1;
            }
        }
        at += 1;
    }
    failed
}

/// What a cargo-nextest line says of a test that ended.
struct NextestLine<'a> {
    status: &'a str,
    seconds: f64,
    binary: &'a str,
    test: &'a str,
}

/// `line` read as cargo-nextest's of a test that ended, passed or not:
/// `PASS [   0.024s] (  48/4304) <binary> <test>`. A test still running, whose
/// time is `[> 10.000s]`, has none yet.
fn nextest_line(line: &str) -> Option<NextestLine<'_>> {
    let (status, rest) = line.trim_start().split_once(" [")?;
    // The run's own `Summary [  59.220s]` is no test's. A test's can hold more
    // than one word, such as `FAIL + LEAK` and `TRY 2 FAIL`.
    if !status
        .chars()
        .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || " +-/".contains(c))
    {
        return None;
    }
    let (time, rest) = rest.split_once(']')?;
    let seconds = time.trim().strip_suffix('s')?.parse().ok()?;
    let rest = rest.trim_start();
    // A counter, `(12/300)`, comes before the binary in newer versions.
    let named = match rest.strip_prefix('(') {
        Some(counted) => counted.split_once(')')?.1.trim_start(),
        None => rest,
    };
    let (binary, test) = named.split_once(' ')?;
    let test = test.trim();
    (!binary.is_empty() && !test.is_empty()).then_some(NextestLine {
        status,
        seconds,
        binary,
        test,
    })
}

/// The test a cargo-nextest line reports as failed.
fn nextest_failure(line: &str) -> Option<FailedTest> {
    let line = nextest_line(line)?;
    is_failure(line.status).then(|| FailedTest::Nextest {
        binary: line.binary.to_owned(),
        test: line.test.to_owned(),
    })
}

/// The `count` tests that took longest of a cargo-nextest run whose output is
/// `log`, passed or failed, one line each, the longest first; none for any
/// other output. A passing run otherwise hides a test near its limit.
pub(crate) fn slowest_tests(log: &str, count: usize) -> Vec<String> {
    let lines: Vec<String> = log.lines().map(plain).collect();
    let mut tests: Vec<NextestLine> = lines.iter().filter_map(|line| nextest_line(line)).collect();
    tests.sort_by(|a, b| b.seconds.total_cmp(&a.seconds));
    // A failed test is named twice, once as it ends and once in the summary.
    let mut named = BTreeSet::new();
    tests
        .into_iter()
        .filter(|line| named.insert((line.binary, line.test)))
        .take(count)
        .map(|line| format!("{:.1} s: {} {}", line.seconds, line.binary, line.test))
        .collect()
}

/// The first error `text`, a cargo step's output with its colour codes
/// taken out, reports: a compiler or Clippy error with the file and line
/// of its `-->` line, a rustfmt difference with its file and line, or the
/// first line that starts with `error`.
pub(crate) fn first_error(text: &str) -> Option<String> {
    let lines: Vec<&str> = text.lines().collect();
    for (at, line) in lines.iter().enumerate() {
        if line.starts_with("Diff in ") {
            return Some(line.trim_end_matches(':').to_owned());
        }
        if line.starts_with("error") {
            // The compiler's location follows its message within a few
            // lines, before the next diagnostic starts.
            let location = lines[at + 1..]
                .iter()
                .take_while(|next| !next.starts_with("error") && !next.starts_with("warning"))
                .find_map(|next| next.trim_start().strip_prefix("--> "));
            return Some(match location {
                Some(location) => format!("{line} at {location}"),
                None => (*line).to_owned(),
            });
        }
    }
    None
}

/// What a failed cargo step's output, `log`, names, one line each: its
/// failed tests, or else its first error, or nothing when it names
/// neither.
pub(crate) fn summary(log: &str) -> Vec<String> {
    let text: String = log.lines().map(|line| plain(line) + "\n").collect();
    let tests = failed_tests(&text);
    if tests.is_empty() {
        first_error(&text).into_iter().collect()
    } else {
        tests
            .into_iter()
            .map(|test| format!("failed test: {test}"))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Both forms of a colour code are taken out, and nothing else.
    #[test]
    fn colour_codes_are_taken_out() {
        assert_eq!(
            plain("^[[31;1m        FAIL^[[0m [ 2.2s] \u{1b}[35;1mbin\u{1b}[0m t ^[x [y"),
            "        FAIL [ 2.2s] bin t ^[x [y"
        );
    }

    /// A nextest run reports each failure twice, once as it ends and once
    /// in the summary, with or without a counter; each is named once.
    #[test]
    fn nextest_failures_are_named_once_with_their_binary() {
        let text = "\
        PASS [   0.024s] (  48/4304) verbatim-app::bin/verbatim tests::a_failed_utterance
        FAIL [   2.247s] (135/306) verbatim-guardian::guardian a_squatter_is_ended
    test a_squatter_is_ended ... FAILED
    failures:
        a_squatter_is_ended
     TIMEOUT [  60.001s] verbatim-agent process::tests::a_child_ends
     Summary [  59.220s] 306 tests run: 304 passed, 2 failed, 0 skipped
        FAIL [   2.247s] (135/306) verbatim-guardian::guardian a_squatter_is_ended
error: test run failed
";
        assert_eq!(
            failed_tests(text),
            [
                FailedTest::Nextest {
                    binary: "verbatim-guardian::guardian".to_owned(),
                    test: "a_squatter_is_ended".to_owned(),
                },
                FailedTest::Nextest {
                    binary: "verbatim-agent".to_owned(),
                    test: "process::tests::a_child_ends".to_owned(),
                },
            ]
        );
    }

    /// Each status of the pinned cargo-nextest that says a test did not pass
    /// names it, and none of a test that passed does. The lines are those of
    /// its own snapshot (`status_line_all_variants`).
    #[test]
    fn every_failing_status_of_nextest_names_its_test() {
        let failing = [
            "        FAIL",
            " FAIL + LEAK",
            "       XFAIL",
            "   LEAK-FAIL",
            "     TIMEOUT",
            "       ABORT",
            "     SIGSEGV",
            "ABORT SIG 40",
            "  TRY 2 FAIL",
            " TRY 2 FL+LK",
            "TRY 2 LKFAIL",
            "   TRY 2 TMT",
            "  TRY 2 SEGV",
            " FLKY-FL 2/2",
        ];
        let passing = [
            "        PASS",
            "        LEAK",
            "TIMEOUT-PASS",
            "        SLOW",
            " SLOW + LEAK",
            " SLOW+TMPASS",
            "  TRY 2 PASS",
            "   FLAKY 2/2",
        ];
        let named = |status: &&str| {
            let line = format!("{status} [   1.000s] ( 10/100) my-binary-id test_name");
            !failed_tests(&line).is_empty()
        };
        let missed: Vec<_> = failing.iter().filter(|status| !named(status)).collect();
        assert_eq!(missed, Vec::<&&str>::new(), "failures not named");
        let wrong: Vec<_> = passing.iter().filter(|status| named(status)).collect();
        assert_eq!(wrong, Vec::<&&str>::new(), "passes named as failures");
    }

    /// The longest come first, passed or failed, each once however often it is
    /// named; a test still running, the summary and other output are none.
    #[test]
    fn the_slowest_tests_of_a_nextest_run_are_named() {
        let log = "\
     Running `target/debug/x` [1.0s] of a build
        SLOW [> 10.000s] (  1/5) verbatim-app tests::hangs
        PASS [   0.024s] (  1/5) verbatim-app::bin/verbatim tests::quick
\u{1b}[32;1m        PASS\u{1b}[0m [   9.756s] (  2/5) \u{1b}[35;1mverbatim-guardian::guardian\u{1b}[0m recorded::near
        FAIL [  10.004s] (  3/5) verbatim-guardian::guardian over
        PASS [   1.250s] verbatim-agent process::uncounted
     Summary [  59.220s] 5 tests run: 4 passed, 1 failed, 0 skipped
        FAIL [  10.004s] (  3/5) verbatim-guardian::guardian over
";
        assert_eq!(
            slowest_tests(log, 3),
            [
                "10.0 s: verbatim-guardian::guardian over",
                "9.8 s: verbatim-guardian::guardian recorded::near",
                "1.2 s: verbatim-agent process::uncounted",
            ]
        );
        assert_eq!(
            slowest_tests("test a ... ok\nerror[E0432]: x\n", 3),
            Vec::<String>::new()
        );
    }

    /// libtest's names come from its closing list, which a doctest's name
    /// with spaces in it reaches whole; its first `failures:` block, of
    /// output, names nothing.
    #[test]
    fn libtest_failures_are_read_from_its_closing_list() {
        let text = "\
test conhost_marker_list ... recording saved
FAILED
test windows_terminal_marker_list ... ok

failures:

---- conhost_marker_list ----
its report is printed above, where it failed

failures:
    conhost_marker_list
    src/lib.rs - Thing::new (line 12)

test result: FAILED. 18 passed; 2 failed; 0 ignored
";
        assert_eq!(
            failed_tests(text),
            [
                FailedTest::Libtest("conhost_marker_list".to_owned()),
                FailedTest::Libtest("src/lib.rs - Thing::new (line 12)".to_owned()),
            ]
        );
    }

    /// A compiler error is given with the location its `-->` line names,
    /// a rustfmt difference with its own, and neither is taken from a
    /// later diagnostic.
    #[test]
    fn the_first_error_carries_its_file_and_line() {
        let compiler = "\
    Checking xtask v0.1.0
warning: unused import
  --> xtask/src/a.rs:1:5
error[E0308]: mismatched types
   |
  --> xtask/src/check.rs:10:5
error: could not compile `xtask`
";
        assert_eq!(
            first_error(compiler).as_deref(),
            Some("error[E0308]: mismatched types at xtask/src/check.rs:10:5")
        );
        assert_eq!(
            first_error("Diff in F:\\v\\xtask\\src\\a.rs:12:\n-x\n+y\n").as_deref(),
            Some("Diff in F:\\v\\xtask\\src\\a.rs:12")
        );
        assert_eq!(
            first_error("error: no location\nerror[E1]: next\n  --> a.rs:1:1\n").as_deref(),
            Some("error: no location")
        );
        assert_eq!(first_error("all fine\n"), None);
    }

    /// A step's summary names its failed tests when it has any, and its
    /// first error otherwise.
    #[test]
    fn the_summary_prefers_the_failed_tests() {
        assert_eq!(
            summary("error: test run failed\n\u{1b}[31m  FAIL\u{1b}[0m [ 1.0s] xtask tests::x\n"),
            ["failed test: xtask tests::x"]
        );
        assert_eq!(
            summary("error: could not compile `x`\n"),
            ["error: could not compile `x`"]
        );
        assert_eq!(summary("finished\n"), Vec::<String>::new());
    }
}
