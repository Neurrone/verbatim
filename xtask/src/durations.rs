//! `cargo xtask e2e-durations <runs>`: rewrites `xtask/e2e-durations.txt`,
//! the table `cargo xtask e2e-plan` sizes the CI groups by, from the `e2e`
//! jobs of the last `<runs>` completed runs of CI on `main` (pushes), read
//! with the `gh` CLI.
//!
//! Every `e2e` job counts, one per group (`e2e (1)`, `e2e (2)`, ...) or
//! the single job of a run before the groups, when it succeeded or failed;
//! a cancelled or skipped one, or one whose log has expired, is left out.
//! A job's log ends with the suite's end-of-run summary, a heading then
//! `summary: <name> <pass|fail> <seconds>s` for each scenario that ran,
//! and a scenario's
//! duration is its summary line's; a job that failed before the summary gives
//! none. Each scenario's figure is the median of its durations, the
//! middle two's mean for an even count.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;
use std::process::{Command, ExitCode, Stdio};

/// Runs the command with its arguments after `e2e-durations`.
pub fn run(args: &[String]) -> ExitCode {
    let [runs] = args else {
        eprintln!("usage: cargo xtask e2e-durations <runs>, such as 30");
        return ExitCode::from(2);
    };
    let runs = match runs.parse::<usize>() {
        Ok(runs) if runs > 0 => runs,
        _ => {
            eprintln!("e2e-durations: {runs:?} is not a whole number of at least 1");
            return ExitCode::from(2);
        }
    };
    match refresh(runs) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("e2e-durations: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Reads the runs' logs and writes the table.
fn refresh(runs: usize) -> Result<(), String> {
    let listed = gh(&[
        "run",
        "list",
        "--workflow",
        "ci.yml",
        "--branch",
        "main",
        "--event",
        "push",
        "--status",
        "completed",
        "--limit",
        &runs.to_string(),
        "--json",
        "databaseId",
        "--jq",
        ".[].databaseId",
    ])?;
    let mut samples: BTreeMap<String, Vec<f64>> = BTreeMap::new();
    let mut used = 0;
    for run in listed.lines() {
        let jobs = gh(&[
            "run",
            "view",
            run,
            "--json",
            "jobs",
            "--jq",
            r#".jobs[] | select((.name == "e2e" or (.name | startswith("e2e ("))) and (.conclusion == "success" or .conclusion == "failure")) | .databaseId"#,
        ])?;
        let mut read_one = false;
        for job in jobs.lines() {
            match gh(&[
                "api",
                // Logs carry the test output's colours.
                "--allow-escape-sequences",
                &format!("repos/{{owner}}/{{repo}}/actions/jobs/{job}/logs"),
            ]) {
                Ok(log) => {
                    for (name, seconds) in durations(&log) {
                        samples.entry(name).or_default().push(seconds);
                    }
                    read_one = true;
                }
                Err(error) => eprintln!("e2e-durations: run {run}, job {job}: {error}; left out"),
            }
        }
        if read_one {
            used += 1;
        }
    }
    if samples.is_empty() {
        return Err(format!(
            "no e2e job log of the last {runs} runs named a scenario"
        ));
    }
    let table = render(&samples, used);
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("e2e-durations.txt");
    std::fs::write(&path, table).map_err(|error| format!("{}: {error}", path.display()))?;
    let sum: f64 = samples.values().map(|values| median(values)).sum();
    eprintln!(
        "e2e-durations: {} scenarios from {used} runs, {:.1} minutes in all, written to xtask/e2e-durations.txt",
        samples.len(),
        sum / 60.0
    );
    Ok(())
}

/// Runs `gh` with `args` and returns its standard output.
fn gh(args: &[&str]) -> Result<String, String> {
    let output = Command::new("gh")
        .args(args)
        .stderr(Stdio::piped())
        .output()
        .map_err(|error| format!("could not run gh: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "gh {} failed: {}",
            args.first().copied().unwrap_or(""),
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    String::from_utf8(output.stdout)
        .map_err(|error| format!("gh printed something not UTF-8: {error}"))
}

/// The table's text: a header, then each scenario's median, by name.
fn render(samples: &BTreeMap<String, Vec<f64>>, runs: usize) -> String {
    let mut text = format!(
        "# The median duration in seconds of each end-to-end scenario on GitHub's\n\
         # runner, over the e2e jobs of {runs} runs of CI on main, written by\n\
         # `cargo xtask e2e-durations`; `cargo xtask e2e-plan` sizes the CI groups\n\
         # by it.\n\
         # One scenario per line: seconds, then the name.\n"
    );
    for (name, values) in samples {
        let _ = writeln!(text, "{:.1} {name}", median(values));
    }
    text
}

/// The median: the middle value, or the middle two's mean.
fn median(values: &[f64]) -> f64 {
    let mut sorted = values.to_vec();
    sorted.sort_by(f64::total_cmp);
    let middle = sorted.len() / 2;
    if sorted.len().is_multiple_of(2) {
        f64::midpoint(sorted[middle - 1], sorted[middle])
    } else {
        sorted[middle]
    }
}

/// The heading the suite prints before its summary lines
/// (`verbatim_e2e::run_summary::HEADING`, which xtask cannot depend on,
/// since it builds on Linux).
const SUMMARY_HEADING: &str = "end-of-run summary, one line per scenario that ran:";

/// Each scenario's duration in one job's log: each
/// `summary: <name> <pass|fail> <seconds>s` line after the heading.
fn durations(log: &str) -> Vec<(String, f64)> {
    let mut headed = false;
    let mut found = Vec::new();
    for line in log.lines() {
        let text = strip_escapes(untimed(line));
        let text = text.trim();
        if text == SUMMARY_HEADING {
            headed = true;
        } else if headed && let Some(rest) = text.strip_prefix("summary: ") {
            let mut words = rest.split_whitespace();
            if let (Some(name), Some("pass" | "fail"), Some(seconds), None) =
                (words.next(), words.next(), words.next(), words.next())
                && let Some(Ok(seconds)) = seconds.strip_suffix('s').map(str::parse::<f64>)
            {
                found.push((name.to_string(), seconds));
            }
        }
    }
    found
}

/// A log line's text, after what is put before it: by GitHub, an RFC 3339
/// time in UTC, such as `2026-11-03T01:27:03.1234567Z `, and by
/// `gh run view --log` the job's and step's names and a tab before that.
fn untimed(line: &str) -> &str {
    let line = line.rsplit('\t').next().unwrap_or(line);
    let is_time = |stamp: &str| {
        stamp.starts_with(|c: char| c.is_ascii_digit())
            && stamp
                .chars()
                .all(|c| c.is_ascii_digit() || "-T:.".contains(c))
    };
    match line.split_once("Z ") {
        Some((stamp, text)) if is_time(stamp) => text,
        _ => line,
    }
}

/// The text without its ANSI colour sequences (`ESC [ ... m`).
fn strip_escapes(text: &str) -> String {
    let mut plain = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            for c in chars.by_ref() {
                if c == 'm' {
                    break;
                }
            }
        } else {
            plain.push(c);
        }
    }
    plain
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_log_with_the_summary_takes_each_duration_from_its_line() {
        let log = "2026-11-03T01:27:10.0000000Z running 2 tests\n\
                   2026-11-03T01:27:40.5000000Z test conhost_typing ... ok\n\
                   2026-11-03T01:28:40.5000000Z test text_box_editing ... FAILED\n\
                   2026-11-03T01:28:41.0000000Z end-of-run summary, one line per scenario that ran:\n\
                   2026-11-03T01:28:41.0000000Z summary: conhost_typing pass 41.2s\n\
                   2026-11-03T01:28:41.0000000Z summary: text_box_editing fail 7.1s\n";
        assert_eq!(
            durations(log),
            vec![
                ("conhost_typing".to_string(), 41.2),
                ("text_box_editing".to_string(), 7.1),
            ]
        );
    }

    #[test]
    fn a_line_from_gh_run_view_has_its_names_before_a_tab() {
        let line = "e2e (2)\tRun the E2E suite\t1970-01-02T00:00:01.5000000Z running 1 tests";
        assert_eq!(untimed(line), "running 1 tests");
    }

    #[test]
    fn the_median_of_an_even_count_is_the_middle_twos_mean() {
        assert_eq!(median(&[4.0, 1.0, 3.0, 2.0]), 2.5);
        assert_eq!(median(&[5.0, 1.0, 3.0]), 3.0);
    }

    #[test]
    fn the_table_lists_each_median_by_name_under_its_header() {
        let mut samples = BTreeMap::new();
        samples.insert("b".to_string(), vec![2.0, 4.0]);
        samples.insert("a".to_string(), vec![1.3]);
        let table = render(&samples, 3);
        assert_eq!(
            table
                .lines()
                .filter(|line| !line.starts_with('#'))
                .collect::<Vec<_>>(),
            vec!["1.3 a", "3.0 b"]
        );
        assert_eq!(
            plan_table(&table),
            vec![("a".to_string(), 1.3), ("b".to_string(), 3.0)]
        );
    }

    /// The table as the planner reads it, by name.
    fn plan_table(text: &str) -> Vec<(String, f64)> {
        let mut entries: Vec<(String, f64)> = crate::plan::parse_durations(text)
            .expect("the planner reads the table")
            .into_iter()
            .collect();
        entries.sort_by(|a, b| a.0.cmp(&b.0));
        entries
    }
}
