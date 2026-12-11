//! `cargo xtask scenario replay [<name>...]`: replays scenarios' recordings,
//! and fails where Verbatim does not say what its recording said.

// Unit tests may panic, index, cast and compute freely
// (`docs/design/lints-and-unsafe.md`, section 1).
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::exit,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::panic_in_result_fn,
        clippy::string_slice,
        clippy::unreachable,
        clippy::unwrap_in_result,
        clippy::unwrap_used
    )
)]

use std::path::{Path, PathBuf};
use std::process::{self, ExitCode};
use std::thread;
use std::time::Duration;

use verbatim_scenario::files::{self, Found};
use verbatim_scenario_replay::report::{Verdict, verdict};
use verbatim_scenario_replay::{Replayed, replay};

/// How long the replays may take, many times what they do: the committed
/// recordings, each replayed twice, take about 40 seconds in a debug build.
const LIMIT: Duration = Duration::from_secs(300);

/// Ends the process once the replays have run for [`LIMIT`], since Core
/// never returns from a job that goes on for ever without waiting.
#[expect(
    clippy::disallowed_methods,
    reason = "paces the watchdog, which waits out the replays' limit"
)]
#[expect(
    clippy::exit,
    reason = "the watchdog's exit ends a replay stuck in a job that never returns, which \
              `main` cannot reach to return its failure"
)]
fn watchdog() {
    thread::sleep(LIMIT);
    println!("FAILED the next replay: a job goes on for ever without waiting");
    process::exit(1);
}

fn main() -> ExitCode {
    thread::spawn(watchdog);
    let mut names: Vec<String> = std::env::args().skip(1).collect();
    // The completeness check's: a departure fails too (`docs/design/recording.md`,
    // section 4.3).
    let exact = names.iter().any(|name| name == "--exact");
    names.retain(|name| name != "--exact");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let found = files::walk(&root).map_err(|problems| problems.join("\n"));
    match found.and_then(|found| chosen(&found, &names)) {
        Ok(chosen) => {
            let mut passed = true;
            for (name, path) in chosen {
                let ran = replay_twice(&path).and_then(|departures| {
                    if exact && !departures.is_empty() {
                        return Err(departures.join("\n"));
                    }
                    Ok(departures)
                });
                passed &= ran.is_ok();
                match ran {
                    Ok(departures) => {
                        println!(
                            "{name}: same speech, no miss, {} departures",
                            departures.len()
                        );
                        for departure in departures {
                            println!("  {departure}");
                        }
                    }
                    Err(text) => {
                        println!("FAILED {name}:\n{text}");
                        println!("record it again with: cargo xtask e2e {name} --keep-recording");
                    }
                }
            }
            if passed {
                ExitCode::SUCCESS
            } else {
                ExitCode::FAILURE
            }
        }
        Err(error) => {
            eprintln!("scenario replay: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Replays the recording at `path` twice: each must say what the recording
/// said with no miss, and the two must do the same (the run-twice check).
fn replay_twice(path: &Path) -> Result<Vec<String>, String> {
    // A folder is replayed by its sealed database.
    let database = if path.is_dir() {
        path.join(verbatim_recording_db::DATABASE)
    } else {
        path.to_path_buf()
    };
    let load = || {
        verbatim_recording_db::load(&database)
            .map_err(|error| format!("{}: {error}", database.display()))
    };
    let first = replay(load()?).map_err(|error| error.to_string())?;
    let second = replay(load()?).map_err(|error| error.to_string())?;
    if let Verdict::Differs(text) = verdict(&first) {
        return Err(text);
    }
    twice(&first, &second)?;
    Ok(first.judge.departures)
}

/// The run-twice check: two replays of one recording said and departed
/// alike.
fn twice(first: &Replayed, second: &Replayed) -> Result<(), String> {
    if first.spoken != second.spoken || first.judge.departures != second.judge.departures {
        return Err(format!(
            "two replays differ:\n  first {:?}\n  second {:?}",
            first.judge.departures, second.judge.departures
        ));
    }
    Ok(())
}

/// The scenarios named, or every one with a recording, each with its
/// recording's path; a name that is a database's or a folder's path is
/// replayed as itself.
fn chosen(found: &[Found], names: &[String]) -> Result<Vec<(String, PathBuf)>, String> {
    let recording = |found: &Found| found.folder().join(verbatim_recording_db::DATABASE);
    if names.is_empty() {
        return Ok(found
            .iter()
            .filter(|found| recording(found).exists())
            .map(|found| (found.scenario.name.clone(), recording(found)))
            .collect());
    }
    names
        .iter()
        .map(|name| {
            let path = Path::new(name);
            if path.is_file() || path.is_dir() {
                return Ok((name.clone(), path.to_path_buf()));
            }
            found
                .iter()
                .find(|found| found.scenario.name == *name)
                .map(|found| (name.clone(), recording(found)))
                .ok_or_else(|| format!("no scenario is named {name}"))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use verbatim_scenario_replay::Replayed;
    use verbatim_scenario_replay::core::Spoken;
    use verbatim_scenario_replay::judge::Judge;

    fn replayed(spoken: Vec<Spoken>, departures: Vec<String>) -> Replayed {
        Replayed {
            spoken,
            recorded: Vec::new(),
            words: BTreeMap::new(),
            judge: Judge {
                misses: Vec::new(),
                departures,
            },
            answered: Vec::new(),
        }
    }

    /// Two replays that said or departed otherwise fail the run-twice
    /// check; two alike pass it.
    #[test]
    fn two_replays_that_differ_fail_the_run_twice_check() {
        let said = || vec![Spoken::StopAll];
        assert!(super::twice(&replayed(said(), Vec::new()), &replayed(said(), Vec::new())).is_ok());
        assert!(
            super::twice(
                &replayed(said(), Vec::new()),
                &replayed(Vec::new(), Vec::new())
            )
            .is_err()
        );
        let departed = vec!["departure".to_owned()];
        assert!(super::twice(&replayed(said(), Vec::new()), &replayed(said(), departed)).is_err());
    }
}
