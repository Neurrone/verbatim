//! `cargo xtask scenario`: NVDA's reference runs of a scenario file, and the
//! snapshot written from what Verbatim said
//! (`docs/design/rewrite/scenarios.md`).

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};

use verbatim_e2e::nvda_run::{self, ENV, RUNS};
use verbatim_e2e::scenario_file;
use verbatim_scenario::files::{self, Found};
use verbatim_scenario::scenario::{Fixture, Reference};
use verbatim_scenario::{accept, speech};

use crate::agent::{self, Agent};
use crate::notepads;
use crate::workspace_root;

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
/// run, and prints where it differs from NVDA's speech.
fn accept(found: &Found) -> Result<(), String> {
    let name = &found.scenario.name;
    let folder = found.folder();
    let said = latest_said(&workspace_root().join("target").join("e2e-runs"), name)?;
    let read = |path: &std::path::Path| {
        fs::read_to_string(path).map_err(|error| format!("{}: {error}", path.display()))
    };
    let optional = |name: &str| {
        let path = folder.join(name);
        path.exists().then(|| read(&path)).transpose()
    };
    let said = speech::parse_snapshot(&read(&said)?)?;
    let parsed =
        |text: Option<String>| text.map_or(Ok(Vec::new()), |text| speech::parse_snapshot(&text));
    let old = parsed(optional(files::SNAPSHOT)?)?;
    let nvda = optional(files::NVDA)?
        .map(|text| speech::parse_nvda(&text))
        .transpose()?
        .unwrap_or_default();
    let snapshot = accept::accept(said, &old);
    fs::create_dir_all(&folder).map_err(|error| format!("{}: {error}", folder.display()))?;
    let path = folder.join(files::SNAPSHOT);
    fs::write(&path, speech::write_snapshot(name, &snapshot))
        .map_err(|error| format!("{}: {error}", path.display()))?;
    println!("{}", accept::review(&snapshot, &nvda));
    Ok(())
}

/// The `said.txt` of the scenario `name`'s latest run under `runs`, where
/// `cargo xtask e2e` keeps each run's folder as `<name>-<run>`: the folder
/// with the highest run number.
fn latest_said(runs: &Path, name: &str) -> Result<PathBuf, String> {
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
            let said = entry.path().join(scenario_file::SAID);
            said.is_file().then_some((run, said))
        })
        .max();
    latest.map(|(_, said)| said).ok_or_else(|| {
        format!(
            "{}: no run of {name} left a said.txt; run `cargo xtask e2e {name}` first",
            runs.display()
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run_with_said(runs: &Path, folder: &str) {
        let dir = runs.join(folder);
        fs::create_dir_all(&dir).expect("creates the run folder");
        fs::write(dir.join(scenario_file::SAID), folder).expect("writes said.txt");
    }

    #[test]
    fn accept_reads_the_highest_numbered_run_of_that_scenario() {
        let runs = std::env::temp_dir().join(format!("xtask-latest-said-{}", std::process::id()));
        let _ = fs::remove_dir_all(&runs);
        run_with_said(&runs, "alpha-2");
        run_with_said(&runs, "alpha-10");
        run_with_said(&runs, "alpha-3");
        run_with_said(&runs, "alpha-beta-99");
        run_with_said(&runs, "other-50");
        fs::write(runs.join("alpha-11.log"), "").expect("writes a log");
        let said = latest_said(&runs, "alpha").expect("finds a run");
        assert_eq!(said, runs.join("alpha-10").join(scenario_file::SAID));
        assert!(latest_said(&runs, "missing").is_err());
        fs::remove_dir_all(&runs).expect("removes the folder");
    }
}
