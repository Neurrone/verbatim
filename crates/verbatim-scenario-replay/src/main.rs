//! `cargo xtask scenario replay [<name>...]`: replays scenarios' recordings,
//! and fails where Verbatim does not say what its recording said, or its
//! recording does not say what the scenario's snapshot holds.
//!
//! A name that is a dump's folder replays the dump from Core's checkpoints
//! (`verbatim_scenario_replay::whole::check_dump`), as the end-to-end
//! suite's `check dump` does.
//!
//! `--keep <name> <folder> [--into <folder>]`, which `cargo xtask e2e <name>
//! --keep-recording` runs, keeps the run recorded in `<folder>` as the
//! scenario's recording where nothing refuses it
//! (`verbatim_scenario_replay::keep`), and otherwise names each reason and
//! fails. It is copied beside the scenario, whose line in
//! `awaiting-recording.txt` goes, or into the folder `--into` names, which
//! leaves the repository as it is.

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

use std::fs;
use std::path::{Path, PathBuf};
use std::process::{self, ExitCode};
use std::thread;
use std::time::Duration;

use verbatim_recording::load::Folder;
use verbatim_scenario::files::{self, Found};
use verbatim_scenario_replay::heard::held_to;
use verbatim_scenario_replay::keep::{Build, Candidate, no_longer_awaiting, refusals};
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
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let found = files::walk(&root).map_err(|problems| problems.join("\n"));
    let done = found.and_then(|found| {
        let arguments: Vec<String> = std::env::args().skip(1).collect();
        match arguments.split_first() {
            Some((first, rest)) if first == "--keep" => {
                Keep::parse(rest).and_then(|keep| keep.run(&found))
            }
            _ => replay_all(&found, arguments),
        }
    });
    match done {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("scenario replay: {error}");
            ExitCode::FAILURE
        }
    }
}

/// What `--keep` was asked to keep.
#[derive(Debug, PartialEq, Eq)]
struct Keep {
    /// The scenario's name.
    name: String,
    /// The folder of its recorded run.
    folder: PathBuf,
    /// Where to copy the recording; none for beside the scenario.
    into: Option<PathBuf>,
}

impl Keep {
    /// The arguments after `--keep`.
    fn parse(arguments: &[String]) -> Result<Self, String> {
        let (name, folder, into) = match arguments {
            [name, folder] => (name, folder, None),
            [name, folder, flag, into] if flag == "--into" => (name, folder, Some(into)),
            _ => return Err("--keep takes a scenario, its run's folder and --into".to_owned()),
        };
        Ok(Self {
            name: name.clone(),
            folder: folder.into(),
            into: into.map(PathBuf::from),
        })
    }

    /// Keeps the recording where nothing refuses it; whether it did.
    fn run(&self, found: &[Found]) -> Result<bool, String> {
        let found = named(found, &self.name)?;
        let refused = match Candidate::load(&self.folder) {
            Ok(candidate) => refusals(
                &candidate,
                &Build::this(),
                &found.scenario,
                found.snapshot()?,
            ),
            Err(refusal) => vec![refusal],
        };
        if !refused.is_empty() {
            println!("NOT KEPT: the recording of {}:", self.name);
            for refusal in &refused {
                println!("- {refusal}");
            }
            return Ok(false);
        }
        let to = self.into.clone().unwrap_or_else(|| found.folder());
        let failed = |path: &Path, error: std::io::Error| format!("{}: {error}", path.display());
        fs::create_dir_all(&to).map_err(|error| failed(&to, error))?;
        let kept = to.join(verbatim_recording_db::DATABASE);
        fs::copy(database_of(&self.folder), &kept).map_err(|error| failed(&kept, error))?;
        println!("KEPT the recording of {}: {}", self.name, kept.display());
        if self.into.is_none() {
            let list = Path::new(env!("CARGO_MANIFEST_DIR")).join("awaiting-recording.txt");
            let text = fs::read_to_string(&list).map_err(|error| failed(&list, error))?;
            fs::write(&list, no_longer_awaiting(&text, &self.name))
                .map_err(|error| failed(&list, error))?;
        }
        Ok(true)
    }
}

/// The scenario of `found` named `name`.
fn named<'a>(found: &'a [Found], name: &str) -> Result<&'a Found, String> {
    found
        .iter()
        .find(|found| found.scenario.name == name)
        .ok_or_else(|| format!("no scenario is named {name}"))
}

/// Replays the recordings `names` names, or every scenario's; whether all
/// passed.
fn replay_all(found: &[Found], mut names: Vec<String>) -> Result<bool, String> {
    // The completeness check's: a departure fails too.
    let exact = names.iter().any(|name| name == "--exact");
    names.retain(|name| name != "--exact");
    let chosen = chosen(found, &names)?;
    for name in &chosen.awaiting {
        println!("{name}: awaiting its recording in the current format");
    }
    let mut passed = true;
    for recording in chosen.replay {
        if let Recorded::Opened(path) = &recording
            && !is_dump(path)
        {
            print_files(path);
        }
        if !replayed(&recording, exact) {
            passed = false;
            if let Some(again) = recording.again() {
                println!("{again}");
            }
        }
    }
    Ok(passed)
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

/// Whether the recording at `database`, whose logs are `folder`, says what the
/// snapshot of the scenario `found` holds, printing what differs.
fn says_its_snapshot(found: &Found, database: &Path, folder: &Folder) -> bool {
    let held = found.snapshot().and_then(|snapshot| {
        let markers =
            verbatim_recording_db::markers(database).map_err(|error| error.to_string())?;
        held_to(folder, &markers, &found.scenario, snapshot).map_err(|error| error.to_string())
    });
    if let Err(error) = &held {
        println!("FAILED {}: its speech: {error}", found.scenario.name);
    }
    held.is_ok()
}

/// Checks each Core of `recording`, and a scenario's speech, and prints what each did, under a
/// heading for each Core where the recording was opened by its path or
/// holds more than one. Whether all passed, a departure failing too when
/// `exact`.
fn replayed(recording: &Recorded, exact: bool) -> bool {
    let (name, path, scenario) = match recording {
        Recorded::Scenario { found, path } => (found.scenario.name.clone(), path, Some(*found)),
        Recorded::Opened(path) => (path.display().to_string(), path, None),
    };
    if is_dump(path) {
        return dump_replayed(&name, path, exact);
    }
    let database = database_of(path);
    let checked = verbatim_recording_db::load(&database)
        .map_err(|error| format!("{}: {error}", database.display()))
        .and_then(|folder| {
            let said = scenario.is_none_or(|found| says_its_snapshot(found, &database, &folder));
            let checked = whole::check(folder).map_err(|error| error.to_string())?;
            Ok((said, checked))
        });
    let (mut passed, checked) = match checked {
        Ok(checked) => checked,
        Err(error) => {
            println!("FAILED {name}:\n{error}");
            return false;
        }
    };
    let headed = matches!(recording, Recorded::Opened(_)) || checked.len() > 1;
    for part in checked {
        if headed {
            println!("{}", heading(&part));
        }
        passed &= printed(&name, part.outcome, exact);
    }
    passed
}

/// Whether `path` is a dump's folder: one holding a dump's record.
fn is_dump(path: &Path) -> bool {
    path.join(verbatim_recording::dump::DUMP_FILE).is_file()
}

/// Checks the dump in `folder` and prints what it did; whether it passed.
fn dump_replayed(name: &str, folder: &Path, exact: bool) -> bool {
    match whole::check_dump(folder) {
        Ok(dump) => {
            let from = dump.base.map_or_else(
                || "Core's start".to_owned(),
                |base| format!("Core's root part at line {base}"),
            );
            let Checked {
                generation,
                readers,
                ..
            } = &dump.checked;
            println!("Core {generation}, with {readers} readers, from {from}:");
            let passed = printed(name, dump.checked.outcome, exact);
            for reader in &dump.not_run {
                println!("FAILED {name}: {reader}");
            }
            passed && dump.not_run.is_empty()
        }
        Err(error) => {
            println!("FAILED {name}: the dump does not load: {error}");
            false
        }
    }
}

/// Prints what one Core's replay listed, `outcome`; whether it passed, a
/// departure failing too when `exact`.
fn printed(name: &str, outcome: Result<Listed, String>, exact: bool) -> bool {
    match outcome {
        Ok(Listed { departures, .. }) if exact && !departures.is_empty() => {
            println!("FAILED {name}:\n{}", departures.join("\n"));
            false
        }
        Ok(Listed {
            departures,
            excused,
            ..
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
            true
        }
        Err(text) => {
            println!("FAILED {name}:\n{text}");
            false
        }
    }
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
enum Recorded<'a> {
    /// A scenario's own.
    Scenario {
        /// The scenario.
        found: &'a Found,
        /// Its database's path.
        path: PathBuf,
    },
    /// One opened by its path, its database's or its folder's.
    Opened(PathBuf),
}

impl Recorded<'_> {
    /// How to record it again; none for one opened by its path, which no
    /// scenario made.
    fn again(&self) -> Option<String> {
        match self {
            Self::Scenario { found, .. } => Some(format!(
                "record it again with: cargo xtask e2e {} --keep-recording",
                found.scenario.name
            )),
            Self::Opened(_) => None,
        }
    }
}

/// What a run replays, and the scenarios it reports as awaiting a
/// recording.
#[derive(Debug, PartialEq, Eq)]
struct Chosen<'a> {
    /// Each recording to replay.
    replay: Vec<Recorded<'a>>,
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
fn chosen<'a>(found: &'a [Found], names: &[String]) -> Result<Chosen<'a>, String> {
    let recording = |found: &Found| found.folder().join(verbatim_recording_db::DATABASE);
    if names.is_empty() {
        let scenarios: Vec<(&Found, PathBuf, bool)> = found
            .iter()
            .map(|found| {
                let path = recording(found);
                let recorded = path.exists();
                (found, path, recorded)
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
            named(found, name).map(|found| Recorded::Scenario {
                found,
                path: recording(found),
            })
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
fn every<'a>(
    scenarios: Vec<(&'a Found, PathBuf, bool)>,
    awaiting: &[&str],
) -> Result<Chosen<'a>, String> {
    let mut chosen = Chosen {
        replay: Vec::new(),
        awaiting: Vec::new(),
    };
    let mut problems = Vec::new();
    for name in awaiting {
        if !scenarios
            .iter()
            .any(|(each, _, _)| each.scenario.name == *name)
        {
            problems.push(format!(
                "{name} is awaiting a recording, but is no scenario"
            ));
        }
    }
    for (found, path, recorded) in scenarios {
        let name = &found.scenario.name;
        let listed = awaiting.contains(&name.as_str());
        match (recorded, listed) {
            (true, false) => chosen.replay.push(Recorded::Scenario { found, path }),
            (false, true) => chosen.awaiting.push(name.clone()),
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
    use std::path::PathBuf;

    use verbatim_scenario::files::Found;
    use verbatim_scenario::scenario::Scenario;

    /// The scenarios of [`super::every`]'s cases: `recorded` and `waiting`.
    fn found() -> [Found; 2] {
        ["recorded", "waiting"].map(|name| Found {
            scenario: Scenario::parse(
                name,
                "reference none a test\nfixture text-box text=\"a\"\n\nbody\npress a\n  until handled\n",
            )
            .unwrap(),
            beside: PathBuf::new(),
        })
    }

    /// [`found`]'s, the first with a recording and the second with none.
    fn scenarios(found: &[Found; 2]) -> Vec<(&Found, PathBuf, bool)> {
        let [recorded, waiting] = found;
        vec![(recorded, "r".into(), true), (waiting, "w".into(), false)]
    }

    /// `--keep` takes a scenario and its run's folder, and beside the scenario
    /// is where it keeps unless told another place.
    #[test]
    fn keep_takes_a_scenario_a_folder_and_where_to() {
        let parse = |arguments: &[&str]| {
            let arguments: Vec<String> = arguments.iter().map(ToString::to_string).collect();
            super::Keep::parse(&arguments)
        };
        let keep = |into: Option<&str>| super::Keep {
            name: "a".to_owned(),
            folder: "f".into(),
            into: into.map(PathBuf::from),
        };
        assert_eq!(parse(&["a", "f"]), Ok(keep(None)));
        assert_eq!(parse(&["a", "f", "--into", "g"]), Ok(keep(Some("g"))));
        assert!(parse(&["a"]).is_err());
        assert!(parse(&["a", "f", "--to", "g"]).is_err());
    }

    /// Keeping a scenario's recording takes its own line from the awaiting
    /// list, and no other.
    #[test]
    fn a_kept_scenario_no_longer_awaits_its_recording() {
        let list = "# menu\nmenu\nmenu_exit\n";
        assert_eq!(
            super::no_longer_awaiting(list, "menu"),
            "# menu\nmenu_exit\n"
        );
    }

    /// A scenario with a recording is replayed and one on the awaiting
    /// list is reported; one with none off the list, one listed with a
    /// recording, and a listed name that is no scenario each fail.
    #[test]
    fn every_scenario_is_replayed_or_awaiting_its_recording() {
        let found = found();
        let scenarios = || scenarios(&found);
        let chosen = super::every(scenarios(), &["waiting"]).unwrap();
        let recorded = super::Recorded::Scenario {
            found: &found[0],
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
        let found = found();
        let chosen = super::every(scenarios(&found), &["waiting"]).unwrap();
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
