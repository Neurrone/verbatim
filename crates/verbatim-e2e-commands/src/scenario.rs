//! `cargo xtask scenario`: NVDA's reference runs of a scenario file, and the
//! snapshot written from what Verbatim said.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use verbatim_e2e::artifacts::{self, FailedBy, RunResult};
use verbatim_e2e::nvda_run::{self, ENV, RUNS};
use verbatim_e2e::scenario_file;
use verbatim_scenario::files::{self, Found};
use verbatim_scenario::scenario::{Fixture, Reference};
use verbatim_scenario::{accept, speech};
use xtask::workspace_root;

use crate::agent::{self, Agent};
use crate::batch_lock::BatchLock;
use crate::notepads;

const USAGE: &str =
    "usage: cargo xtask scenario nvda <name>... | cargo xtask scenario accept <name>";

/// Runs the command's `args`.
pub fn run(args: &[String]) -> ExitCode {
    let names = args.get(1..).unwrap_or_default();
    let found: Result<Vec<&Found>, String> = names.iter().map(|name| find(name)).collect();
    let done = found.and_then(
        |found| match (args.first().map(String::as_str), &found[..]) {
            (Some("nvda"), [_, ..]) => nvda(&found),
            (Some("accept"), [one]) => accept(one),
            _ => Err(USAGE.to_owned()),
        },
    );
    match done {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("xtask scenario: {error}");
            ExitCode::FAILURE
        }
    }
}

fn find(name: &str) -> Result<&'static Found, String> {
    scenario_file::walked()
        .iter()
        .find(|found| found.scenario.name == name)
        .ok_or_else(|| format!("no scenario file is named {name}"))
}

/// Runs each scenario with NVDA alone, twice, and takes the two runs' speech
/// into its folder.
fn nvda(found: &[&Found]) -> Result<(), String> {
    let none = found
        .iter()
        .filter(|found| found.scenario.reference != Reference::Nvda);
    let none: Vec<&str> = none.map(|found| found.scenario.name.as_str()).collect();
    if !none.is_empty() {
        return Err(format!(
            "NVDA runs no reference none scenario: {}",
            none.join(", ")
        ));
    }
    let root = workspace_root();
    let _batch = BatchLock::take(&root.join("target"))?;
    agent::build(root)?;
    let logs = root.join(r"target\nvda-agent");
    fs::create_dir_all(&logs).map_err(|error| format!("{}: {error}", logs.display()))?;
    let _agent = Agent::start(root, &logs, agent::PORT)?;
    for found in found {
        let name = &found.scenario.name;
        let mut fixtures = found.scenario.fixtures.iter();
        let notepad = fixtures.any(|fixture| matches!(fixture, Fixture::Notepad(_)));
        for run in RUNS {
            if notepad {
                let live = notepads::live()?;
                if !live.is_empty() {
                    let heading = format!(
                        "{name}: before run {run}, a Notepad is running, to which a new one \
                         would hand its window (books/dev/src/how-to/troubleshooting.md):"
                    );
                    return Err(notepads::listed(&heading, &live));
                }
            }
            println!("xtask scenario: {name} with NVDA, run {run}");
            let test = Command::new(env!("CARGO"))
                .args(["test", "-p", "verbatim-e2e", "--test", "e2e", "--"])
                .args(["--ignored", "--exact", name, "--test-threads=1"])
                .arg("--nocapture")
                .env(verbatim_e2e::ENDPOINT_ENV, agent::ENDPOINT)
                .env(ENV, run)
                .current_dir(root)
                .status()
                .map_err(|error| error.to_string())?;
            if !test.success() {
                let failed = format!("{name}: run {run} left no speech");
                if !notepad {
                    return Err(failed);
                }
                // A launch that opened no window waited on one of these.
                let live = notepads::live().map_err(|error| format!("{failed}; {error}"))?;
                if live.is_empty() {
                    return Err(format!("{failed}; no Notepad.exe is alive"));
                }
                return Err(notepads::listed(&format!("{failed}; alive now:"), &live));
            }
        }
        nvda_run::keep(found).map_err(|error| format!("{name}: {error}"))?;
        println!("xtask scenario: wrote {}", found.folder().display());
    }
    Ok(())
}

/// Writes the scenario's snapshot from what Verbatim said in its last live
/// run, and prints that run, its result, each step that is new, changed or gone and where
/// the snapshot differs from NVDA's speech.
fn accept(found: &Found) -> Result<(), String> {
    let name = &found.scenario.name;
    let folder = found.folder();
    let run = latest_run(&workspace_root().join("target").join("e2e-runs"), name)?;
    let result = acceptable(&run)?;
    let read = |path: &std::path::Path| {
        fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))
    };
    let optional = |name: &str| {
        let path = folder.join(name);
        path.exists().then(|| read(&path)).transpose()
    };
    let said = speech::parse_snapshot(&read(&run.join(scenario_file::SAID))?)?;
    let parsed =
        |text: Option<String>| text.map_or(Ok(Vec::new()), |text| speech::parse_snapshot(&text));
    let old = parsed(optional(files::SNAPSHOT)?)?;
    let nvda = optional(files::NVDA)?
        .map(|text| speech::parse_nvda(&text))
        .transpose()?
        .unwrap_or_default();
    let headings = found.scenario.headings();
    let (done, steps) = (said.len(), headings.len());
    let accepted = accept::accept(said, &old, &headings)
        .map_err(|error| format!("{}: {error}; run it again", run.display()))?;
    let snapshot = accepted.snapshot();
    fs::create_dir_all(&folder).map_err(|error| format!("{}: {error}", folder.display()))?;
    let path = folder.join(files::SNAPSHOT);
    fs::write(&path, speech::write_snapshot(name, &snapshot))
        .map_err(|error| format!("{}: {error}", path.display()))?;
    println!(
        "xtask scenario: {name}'s snapshot is from the run {}, whose result is {result}",
        run.display()
    );
    if done < steps {
        println!(
            "xtask scenario: that run stopped after step {done} of {steps}, and the steps after it \
             that the snapshot had are as they were; run it again"
        );
    }
    if snapshot == old {
        println!("xtask scenario: no step has changed");
    }
    println!("{}", accepted.review(&nvda));
    Ok(())
}

/// The result of the run whose artifacts are in `run`, whose speech may be
/// accepted.
///
/// # Errors
///
/// The run failed by something other than its speech, so what it said is no
/// whole run's, or it left no result.
fn acceptable(run: &Path) -> Result<String, String> {
    let refused = |why: &str| {
        let run = run.display();
        Err(format!(
            "{run}: {why}, so its speech is not accepted; mend that and run it again. \
             Its whole report is in {run}.log"
        ))
    };
    match artifacts::read_result(run) {
        Some(result @ (RunResult::Pass | RunResult::NoSnapshot)) => Ok(result.word().to_owned()),
        Some(RunResult::Fail {
            first_error,
            by: FailedBy::SpeechAlone,
        }) => Ok(format!("fail: {first_error}")),
        Some(RunResult::Fail {
            first_error,
            by: FailedBy::Other,
        }) => refused(&format!(
            "the run did not fail by its speech alone ({first_error})"
        )),
        None => refused("the run left no result"),
    }
}

/// The artifacts of the scenario `name`'s latest run under `runs` that left a
/// `said.txt`, where
/// `cargo xtask e2e` keeps each run's folder as `<name>-<run>`: the folder
/// with the highest run number.
fn latest_run(runs: &Path, name: &str) -> Result<PathBuf, String> {
    let entries = fs::read_dir(runs).map_err(|error| {
        format!(
            "{}: {error}; run `cargo xtask e2e {name}` first",
            runs.display()
        )
    })?;
    let prefix = format!("{name}-");
    let latest = entries
        .filter_map(Result::ok)
        .filter_map(|entry| {
            let file_name = entry.file_name();
            let run = file_name
                .to_str()?
                .strip_prefix(&prefix)?
                .parse::<u32>()
                .ok()?;
            let kept = entry.path();
            kept.join(scenario_file::SAID)
                .is_file()
                .then_some((run, kept))
        })
        .max();
    latest.map(|(_, kept)| kept).ok_or_else(|| {
        format!(
            "{}: no run of {name} left a said.txt; run `cargo xtask e2e {name}` first",
            runs.display()
        )
    })
}

#[cfg(test)]
mod tests {
    use verbatim_e2e::artifacts::ScenarioSummary;

    use super::*;

    fn run_with_said(runs: &Path, folder: &str) {
        let dir = runs.join(folder);
        fs::create_dir_all(&dir).expect("creates the run folder");
        fs::write(dir.join(scenario_file::SAID), folder).expect("writes said.txt");
    }

    #[test]
    fn accept_reads_the_highest_numbered_run_of_that_scenario() {
        let runs = verbatim_test_temp::TempFolder::new("xtask-latest-said");
        run_with_said(&runs, "alpha-2");
        run_with_said(&runs, "alpha-10");
        run_with_said(&runs, "alpha-3");
        run_with_said(&runs, "alpha-beta-99");
        run_with_said(&runs, "other-50");
        fs::write(runs.join("alpha-11.log"), "").expect("writes a log");
        let run = latest_run(&runs, "alpha").expect("finds a run");
        assert_eq!(run, runs.join("alpha-10"));
        assert!(latest_run(&runs, "missing").is_err());
    }

    /// What a run said is accepted only where nothing but its speech failed.
    #[test]
    fn a_run_that_failed_by_more_than_its_speech_is_refused() {
        let run = verbatim_test_temp::TempFolder::new("xtask-acceptable");
        assert!(acceptable(&run).is_err(), "no result");
        let of = |result: RunResult| {
            let summary = ScenarioSummary::new("a", result, None);
            summary.write(&run).expect("writes the summary");
            acceptable(&run)
        };
        assert_eq!(of(RunResult::Pass).as_deref(), Ok("pass"));
        let speech = RunResult::failed_by("step 1: other words", FailedBy::SpeechAlone);
        assert_eq!(of(speech).as_deref(), Ok("fail: step 1: other words"));
        let refused = of(RunResult::failed("a crash")).expect_err("a crash");
        assert!(refused.contains("(a crash)"), "{refused}");
    }
}
