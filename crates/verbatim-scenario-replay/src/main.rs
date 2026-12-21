//! `cargo xtask scenario replay [<name>...]`: replays scenarios' recordings,
//! and fails where Verbatim does not say what its recording said.

// Unit tests may panic, index, cast and compute freely.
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
use verbatim_scenario_replay::whole::{self, Checked, Listed};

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
    // The completeness check's: a departure fails too.
    let exact = names.iter().any(|name| name == "--exact");
    names.retain(|name| name != "--exact");
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let found = files::walk(&root).map_err(|problems| problems.join("\n"));
    match found.and_then(|found| chosen(&found, &names)) {
        Ok(chosen) => {
            for name in &chosen.awaiting {
                println!("{name}: awaiting its recording in the current format");
            }
            let mut passed = true;
            for recording in chosen.replay {
                if let Recorded::Opened(path) = &recording {
                    print_files(path);
                }
                if !replayed(&recording, exact) {
                    passed = false;
                    if let Some(again) = recording.again() {
                        println!("{again}");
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

/// The sealed database of the recording at `path`, the database's own or
/// its folder's.
fn database_of(path: &Path) -> PathBuf {
    if path.is_dir() {
        path.join(verbatim_recording_db::DATABASE)
    } else {
        path.to_path_buf()
    }
}

/// Says which extra files the recording at `path` has, as `recording print`
/// does. The replay needs none of them, so a list that cannot be read is
/// said and stops nothing.
fn print_files(path: &Path) {
    let database = database_of(path);
    if let Err(error) = verbatim_recording_db::print_files(&database, &mut std::io::stdout()) {
        println!(
            "The extra files of {} cannot be listed: {error}",
            database.display()
        );
    }
}

/// Checks each Core of `recording`, and prints what each did, under a
/// heading for each Core where the recording was opened by its path or
/// holds more than one. Whether all passed, a departure failing too when
/// `exact`.
fn replayed(recording: &Recorded, exact: bool) -> bool {
    let (name, path) = match recording {
        Recorded::Scenario { name, path } => (name.clone(), path),
        Recorded::Opened(path) => (path.display().to_string(), path),
    };
    let database = database_of(path);
    let checked = verbatim_recording_db::load(&database)
        .map_err(|error| format!("{}: {error}", database.display()))
        .and_then(|folder| whole::check(folder).map_err(|error| error.to_string()));
    let checked = match checked {
        Ok(checked) => checked,
        Err(error) => {
            println!("FAILED {name}:\n{error}");
            return false;
        }
    };
    let headed = matches!(recording, Recorded::Opened(_)) || checked.len() > 1;
    let mut passed = true;
    for part in checked {
        if headed {
            println!("{}", heading(&part));
        }
        match part.outcome {
            Ok(Listed { departures, .. }) if exact && !departures.is_empty() => {
                passed = false;
                println!("FAILED {name}:\n{}", departures.join("\n"));
            }
            Ok(Listed {
                departures,
                excused,
            }) => {
                println!(
                    "{name}: same speech, no miss, {} departures, {} excused",
                    departures.len(),
                    excused.len()
                );
                for departure in &departures {
                    println!("  {departure}");
                }
                for excuse in &excused {
                    println!("  {excuse}");
                }
            }
            Err(text) => {
                passed = false;
                println!("FAILED {name}:\n{text}");
            }
        }
    }
    passed
}

/// The heading of a recording's part.
fn heading(part: &Checked) -> String {
    let Checked {
        generation,
        readers,
        ..
    } = part;
    format!("Core {generation}, with {readers} readers:")
}

/// The scenarios awaiting a recording in the current format, one name a
/// line, `#` beginning a comment.
const AWAITING: &str = include_str!("../awaiting-recording.txt");

/// A recording to replay.
#[derive(Debug, PartialEq, Eq)]
enum Recorded {
    /// A scenario's own.
    Scenario {
        /// The scenario's name.
        name: String,
        /// Its database's path.
        path: PathBuf,
    },
    /// One opened by its path, its database's or its folder's.
    Opened(PathBuf),
}

impl Recorded {
    /// How to record it again; none for one opened by its path, which no
    /// scenario made.
    fn again(&self) -> Option<String> {
        match self {
            Self::Scenario { name, .. } => Some(format!(
                "record it again with: cargo xtask e2e {name} --keep-recording"
            )),
            Self::Opened(_) => None,
        }
    }
}

/// What a run replays, and the scenarios it reports as awaiting a
/// recording.
#[derive(Debug, PartialEq, Eq)]
struct Chosen {
    /// Each recording to replay.
    replay: Vec<Recorded>,
    /// Each scenario on the awaiting list, by name.
    awaiting: Vec<String>,
}

/// The names on the awaiting list `text`.
fn awaiting(text: &str) -> Vec<&str> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'))
        .collect()
}

/// The scenarios named, or every one; a name that is a database's or a
/// folder's path opens the recording there.
fn chosen(found: &[Found], names: &[String]) -> Result<Chosen, String> {
    let recording = |found: &Found| found.folder().join(verbatim_recording_db::DATABASE);
    if names.is_empty() {
        let scenarios: Vec<(String, PathBuf, bool)> = found
            .iter()
            .map(|found| {
                let path = recording(found);
                let recorded = path.exists();
                (found.scenario.name.clone(), path, recorded)
            })
            .collect();
        return every(scenarios, &awaiting(AWAITING));
    }
    let replay = names
        .iter()
        .map(|name| {
            let path = Path::new(name);
            if path.is_file() || path.is_dir() {
                return Ok(Recorded::Opened(path.to_path_buf()));
            }
            found
                .iter()
                .find(|found| found.scenario.name == *name)
                .map(|found| Recorded::Scenario {
                    name: name.clone(),
                    path: recording(found),
                })
                .ok_or_else(|| format!("no scenario is named {name}"))
        })
        .collect::<Result<_, String>>()?;
    Ok(Chosen {
        replay,
        awaiting: Vec::new(),
    })
}

/// Every scenario of `scenarios`, each with its recording's path and
/// whether it has one, checked against the awaiting list `awaiting`: one
/// with a recording is replayed, and one with none is reported when it is
/// on the list; one with none off the list, one on the list with a
/// recording, and a name on the list that is no scenario each fail.
fn every(scenarios: Vec<(String, PathBuf, bool)>, awaiting: &[&str]) -> Result<Chosen, String> {
    let mut chosen = Chosen {
        replay: Vec::new(),
        awaiting: Vec::new(),
    };
    let mut problems = Vec::new();
    for name in awaiting {
        if !scenarios.iter().any(|(each, _, _)| each == name) {
            problems.push(format!(
                "{name} is awaiting a recording, but is no scenario"
            ));
        }
    }
    for (name, path, recorded) in scenarios {
        let listed = awaiting.contains(&name.as_str());
        match (recorded, listed) {
            (true, false) => chosen.replay.push(Recorded::Scenario { name, path }),
            (false, true) => chosen.awaiting.push(name),
            (false, false) => problems.push(format!(
                "{name} has no recording and is not awaiting one: record it with \
                 cargo xtask e2e {name} --keep-recording, or add it to awaiting-recording.txt"
            )),
            (true, true) => problems.push(format!(
                "{name} has a recording but is listed as awaiting one: delete its line in \
                 awaiting-recording.txt"
            )),
        }
    }
    if problems.is_empty() {
        Ok(chosen)
    } else {
        Err(problems.join("\n"))
    }
}

#[cfg(test)]
mod tests {
    /// The scenarios of [`super::every`]'s cases: `recorded` has a
    /// recording, `waiting` has none.
    fn scenarios() -> Vec<(String, std::path::PathBuf, bool)> {
        vec![
            ("recorded".to_owned(), "r".into(), true),
            ("waiting".to_owned(), "w".into(), false),
        ]
    }

    /// A scenario with a recording is replayed and one on the awaiting
    /// list is reported; one with none off the list, one listed with a
    /// recording, and a listed name that is no scenario each fail.
    #[test]
    fn every_scenario_is_replayed_or_awaiting_its_recording() {
        let chosen = super::every(scenarios(), &["waiting"]).unwrap();
        let recorded = super::Recorded::Scenario {
            name: "recorded".to_owned(),
            path: "r".into(),
        };
        assert_eq!(chosen.replay, vec![recorded]);
        assert_eq!(chosen.awaiting, vec!["waiting".to_owned()]);
        let unlisted = super::every(scenarios(), &[]).unwrap_err();
        assert!(unlisted.contains("waiting has no recording"), "{unlisted}");
        let stale = super::every(scenarios(), &["waiting", "recorded"]).unwrap_err();
        assert!(stale.contains("recorded has a recording"), "{stale}");
        let unknown = super::every(scenarios(), &["waiting", "gone"]).unwrap_err();
        assert!(unknown.contains("gone is awaiting"), "{unknown}");
    }

    /// Only a scenario's own recording is said to be recorded again; one
    /// opened by its path has no scenario to run.
    #[test]
    fn only_a_scenarios_recording_is_recorded_again() {
        let again = |name: &str| {
            let chosen = super::chosen(&[], &[name.to_owned()]).unwrap();
            chosen.replay.iter().find_map(super::Recorded::again)
        };
        assert_eq!(again(env!("CARGO_MANIFEST_DIR")), None);
        let chosen = super::every(scenarios(), &["waiting"]).unwrap();
        assert_eq!(
            chosen.replay[0].again().unwrap(),
            "record it again with: cargo xtask e2e recorded --keep-recording"
        );
    }

    /// The committed list names only scenarios, and reads its comments as
    /// none.
    #[test]
    fn the_awaiting_list_reads_names_without_its_comments() {
        let names = super::awaiting(super::AWAITING);
        assert!(names.contains(&"verbatim_menu_exit"), "{names:?}");
        assert!(names.iter().all(|name| !name.contains(' ')), "{names:?}");
    }
}
