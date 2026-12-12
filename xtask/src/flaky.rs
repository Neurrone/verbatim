//! `cargo xtask flaky <run-id>`: the tests and scenarios a GitHub Actions
//! run failed, each matched to the known failures, `docs/flaky-tests.md`,
//! by the exact name an entry gives. It reads the run's failed steps' logs
//! with `gh run view <id> --log-failed` and changes nothing.
//!
//! An entry is a `##` section of that file; the names it gives are the
//! backticked words of its heading and of its top-level items, other than
//! their `How`, `Cause` and `Fix` items. A failure matches an entry when
//! one of those names is exactly its name: a libtest test's or scenario's
//! name, or for cargo-nextest's, `<binary> <test>`, `<binary>::<test>` or
//! the test's name alone, the three forms the file writes.

use std::process::{Command, ExitCode};

use crate::failures::{self, FailedTest};

/// One `##` section of the known failures.
#[derive(Debug, PartialEq, Eq)]
struct Entry {
    heading: String,
    /// The exact names it gives.
    names: Vec<String>,
}

/// The backticked words of `line`.
fn backticked(line: &str) -> impl Iterator<Item = &str> {
    line.split('`').skip(1).step_by(2)
}

/// The entries of `doc`, the known failures' text.
fn entries(doc: &str) -> Vec<Entry> {
    let mut entries: Vec<Entry> = Vec::new();
    for line in doc.lines() {
        if let Some(heading) = line.strip_prefix("## ") {
            entries.push(Entry {
                heading: heading.to_owned(),
                names: backticked(heading).map(str::to_owned).collect(),
            });
            continue;
        }
        let Some(item) = line.strip_prefix("- ") else {
            continue;
        };
        if ["How", "Cause", "Fix"]
            .iter()
            .any(|part| item.starts_with(part))
        {
            continue;
        }
        if let Some(entry) = entries.last_mut() {
            entry.names.extend(backticked(item).map(str::to_owned));
        }
    }
    entries
}

/// The names `failed` can be given by in the known failures.
fn forms(failed: &FailedTest) -> Vec<String> {
    match failed {
        FailedTest::Nextest { binary, test } => vec![
            format!("{binary} {test}"),
            format!("{binary}::{test}"),
            test.clone(),
        ],
        FailedTest::Libtest(name) => vec![name.clone()],
    }
}

/// The headings of the entries that give `failed`'s name.
fn known<'a>(failed: &FailedTest, entries: &'a [Entry]) -> Vec<&'a str> {
    let forms = forms(failed);
    entries
        .iter()
        .filter(|entry| entry.names.iter().any(|name| forms.contains(name)))
        .map(|entry| entry.heading.as_str())
        .collect()
}

/// `gh run view --log-failed`'s output, `log`, by job, in the order the
/// jobs come: each line is the job's name, the step's, and the time
/// followed by the text, between tabs.
fn by_job(log: &str) -> Vec<(String, String)> {
    let mut jobs: Vec<(String, String)> = Vec::new();
    for line in log.lines() {
        let mut fields = line.splitn(3, '\t');
        let (Some(job), Some(_step), Some(stamped)) = (fields.next(), fields.next(), fields.next())
        else {
            continue;
        };
        let text = match stamped.split_once(' ') {
            Some((time, text)) if time.ends_with('Z') => text,
            Some(_) | None => stamped,
        };
        let text = failures::plain(text);
        match jobs.last_mut() {
            Some((last, lines)) if last == job => {
                lines.push_str(&text);
                lines.push('\n');
            }
            Some(_) | None => jobs.push((job.to_owned(), text + "\n")),
        }
    }
    jobs
}

/// The report's lines for `log`, a run's failed logs, against `doc`, the
/// known failures: `known: <name>: <heading>` for each entry that names a
/// failure, `new: <name>` for a failure none names, and `unnamed: <job>`
/// for a failed job whose log names no failed test.
fn report(log: &str, doc: &str) -> Vec<String> {
    let entries = entries(doc);
    let mut lines = Vec::new();
    for (job, text) in by_job(log) {
        let failed = failures::failed_tests(&text);
        if failed.is_empty() {
            lines.push(format!("unnamed: {job}: its log names no failed test"));
        }
        for test in failed {
            let headings = known(&test, &entries);
            if headings.is_empty() {
                lines.push(format!("new: {test}"));
            }
            for heading in headings {
                lines.push(format!("known: {test}: {heading}"));
            }
        }
    }
    lines
}

/// Runs the command.
pub fn run(rest: &[String]) -> ExitCode {
    let [id] = rest else {
        eprintln!("usage: cargo xtask flaky <run-id>");
        return ExitCode::from(2);
    };
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_digit()) {
        eprintln!("xtask flaky: a run's id is a number, not {id}");
        return ExitCode::from(2);
    }
    let root = crate::workspace_root();
    let doc = match std::fs::read_to_string(root.join("docs").join("flaky-tests.md")) {
        Ok(doc) => doc,
        Err(error) => {
            eprintln!("xtask flaky: could not read docs/flaky-tests.md: {error}");
            return ExitCode::FAILURE;
        }
    };
    let output = match Command::new("gh")
        .args(["run", "view", id, "--log-failed"])
        .current_dir(root)
        .output()
    {
        Ok(output) => output,
        Err(error) => {
            eprintln!("xtask flaky: could not run gh: {error}");
            return ExitCode::FAILURE;
        }
    };
    if !output.status.success() {
        eprintln!(
            "xtask flaky: gh run view {id} --log-failed failed ({}): {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        );
        return ExitCode::FAILURE;
    }
    let log = String::from_utf8_lossy(&output.stdout);
    let lines = report(&log, &doc);
    if lines.is_empty() {
        println!("xtask flaky: run {id} has no failed step");
    }
    for line in lines {
        println!("{line}");
    }
    ExitCode::SUCCESS
}

#[cfg(test)]
mod tests {
    use super::*;

    const DOC: &str = "\
# Known failing and flaky tests

A paragraph naming `not_an_entry`.

## Settings' suggestions list replaced as it opens

- Scenario: `settings_search_suggestions_reentered`, local-only, which holds the steps of `settings_search_suggestions`.
- How: in `settings_system_page`, nothing was said.
- Fix: none.

## `windows_terminal_control_flood`'s command marks steps

- `quit_inside_a_file_dialog` on GitHub's runner
  - How: as above, in `nested_name`.

## mockapp's call-count tests

- `mockapp::call_counts uia_focus_chains_stop` once in `cargo xtask ci`.
- `mockapp::remote_ops::a_forms_menu_item_is_checked` in `ci`.
- verbatim-synth-host `a_cancelled_utterance_ends` on the runner.
";

    /// An entry gives the backticked names of its heading and its
    /// top-level items, and none from its How, Cause and Fix parts, its
    /// nested items or text before the first heading.
    #[test]
    fn an_entry_gives_its_headings_and_top_level_items_names() {
        let entries = entries(DOC);
        assert_eq!(entries.len(), 3);
        assert_eq!(
            entries[0].names,
            [
                "settings_search_suggestions_reentered",
                "settings_search_suggestions"
            ]
        );
        assert_eq!(
            entries[1].names,
            [
                "windows_terminal_control_flood",
                "quit_inside_a_file_dialog"
            ]
        );
        assert_eq!(
            entries[2].names,
            [
                "mockapp::call_counts uia_focus_chains_stop",
                "cargo xtask ci",
                "mockapp::remote_ops::a_forms_menu_item_is_checked",
                "ci",
                "a_cancelled_utterance_ends",
            ]
        );
    }

    /// Each failure is matched by its exact name in any of the forms the
    /// file writes, and only by it.
    #[test]
    fn failures_are_matched_by_exact_name() {
        // Two jobs' failed steps, as `gh run view --log-failed` prints
        // them, colour codes and GitHub's time stamps included.
        let log = "\
e2e (1)\tUNKNOWN STEP\t2026-12-11T18:25:44.7110089Z failures:
e2e (1)\tUNKNOWN STEP\t2026-12-11T18:25:44.7110665Z     settings_search_suggestions
e2e (1)\tUNKNOWN STEP\t2026-12-11T18:25:44.7110665Z     settings_system_page
e2e (1)\tUNKNOWN STEP\t2026-12-11T18:25:44.7110665Z     quit_inside_a_file_dialog_two
e2e (1)\tUNKNOWN STEP\t2026-12-11T18:25:44.7112027Z
ci\tRun CI checks\t2026-12-12T06:30:17.7450451Z ^[[31;1m        FAIL^[[0m [   2.247s] (135/306) ^[[35;1mmockapp::call_counts^[[0m ^[[34;1muia_focus_chains_stop^[[0m
ci\tRun CI checks\t2026-12-12T06:30:17.7450451Z         FAIL [   1.000s] (136/306) mockapp::remote_ops a_forms_menu_item_is_checked
ci\tRun CI checks\t2026-12-12T06:30:17.7450451Z         FAIL [   1.000s] (137/306) verbatim-synth-host::hosting a_cancelled_utterance_ends
ci\tRun CI checks\t2026-12-12T06:30:17.7450451Z         FAIL [   1.000s] (138/306) xtask tests::a_cancelled_utterance_ends_late
ci-linux\tRun CI checks\t2026-12-12T02:07:49.0106430Z gate: failed (the total must be at least 90%)
";
        assert_eq!(
            report(log, DOC),
            [
                "known: settings_search_suggestions: Settings' suggestions list replaced as it opens",
                "new: settings_system_page",
                "new: quit_inside_a_file_dialog_two",
                "known: mockapp::call_counts uia_focus_chains_stop: mockapp's call-count tests",
                "known: mockapp::remote_ops a_forms_menu_item_is_checked: mockapp's call-count tests",
                "known: verbatim-synth-host::hosting a_cancelled_utterance_ends: mockapp's call-count tests",
                "new: xtask tests::a_cancelled_utterance_ends_late",
                "unnamed: ci-linux: its log names no failed test",
            ]
        );
    }
}
