//! `cargo xtask scenario`: NVDA's recording runs of a scenario file, and the
//! snapshot written from what Verbatim said
//! (`docs/design/rewrite/scenarios.md`).

use std::fs;
use std::process::{Command, ExitCode};

use verbatim_e2e::nvda_run::{self, COMMIT_ENV, ENV, RUNS};
use verbatim_e2e::{artifacts, scenario_file};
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

/// Runs each scenario with NVDA alone and with the recorder, twice each, and
/// takes what the two recorded runs made into its folder.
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
    // Read as the recorder is built, since a later commit is not its.
    let commit = commit()?;
    agent::build(root)?;
    let built = Command::new(env!("CARGO"))
        .args(["build", "--package", "verbatim-capture"])
        .current_dir(root)
        .status();
    if !built.is_ok_and(|status| status.success()) {
        return Err("the recorder did not build".to_owned());
    }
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
                .env(COMMIT_ENV, &commit)
                .current_dir(root)
                .status()
                .map_err(|error| error.to_string())?;
            if !test.success() {
                let failed = format!("{name}: run {run} made no recording");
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

/// The commit checked out.
fn commit() -> Result<String, String> {
    let output = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .current_dir(workspace_root())
        .output()
        .map_err(|error| format!("git: {error}"))?;
    if !output.status.success() {
        return Err("git could not name the commit".to_owned());
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// Writes the scenario's snapshot from what Verbatim said in its last live
/// run, and prints where it differs from NVDA's speech.
fn accept(found: &Found) -> Result<(), String> {
    let name = &found.scenario.name;
    let folder = found.folder();
    let said =
        artifacts::scenario_dir(&artifacts::artifacts_root(), name).join(scenario_file::SAID);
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
