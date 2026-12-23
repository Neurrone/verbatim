//! `cargo xtask scenario replay [<name>...]`: replays scenarios' recordings,
//! and fails where Verbatim does not say what its recording said, or its
//! recording does not say what the scenario's snapshot holds.
//!
//! A name that is a dump's folder replays the dump from Core's checkpoints
//! (`verbatim_scenario_replay::whole::check_dump`), and names each reader the
//! replay lacks, failing for each that is a miss.
//!
//! Of several, four are replayed at once, each by this program run again with
//! that one's name ([`apart`]), so nothing a process holds is shared between two
//! replays, each has all its memory given back, and a panic or a hang ends its
//! own alone. What each said is printed whole, in the order they were asked for.
//!
//! Each recording or dump is replayed once and judged. `--checks`, anywhere among
//! the arguments, also has Core and the readers go on from their own saved states
//! (`verbatim_scenario_replay::checks`), which must change nothing; what
//! `--check-dump` and `--keep` ask always includes it.
//!
//! `--check-dump <folder>`, which the end-to-end suite's `check dump` runs,
//! replays the dump in `<folder>` so and fails too where the replay shows less
//! than such a scenario asks (`DumpChecked::unshown`).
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
use std::io::{self, Write as _};
use std::num::NonZeroU64;
use std::path::{Path, PathBuf};
use std::process::{self, Command, ExitCode, Output};
use std::sync::{Mutex, PoisonError, mpsc};
use std::thread;
use std::time::{Duration, Instant};

use verbatim_recording::load::Folder;
use verbatim_scenario::files::{self, Found};
use verbatim_scenario::scenario::Check;
use verbatim_scenario_replay::checks::Restores;
use verbatim_scenario_replay::heard::held_to;
use verbatim_scenario_replay::keep::{Build, Candidate, awaited, no_longer_awaiting, refusals};
use verbatim_scenario_replay::whole::{self, Checked, Checks, DumpChecked, Listed, Of};

/// The argument that asks for [`Checks::Restores`].
const CHECKS: &str = "--checks";

/// How long a scenario's recording may take, or one that is to be kept as its:
/// loaded, replayed and checked. One opened by its path, or a dump, may be of any
/// length, and takes as long as it needs.
const LIMIT: Duration = Duration::from_secs(30);

/// How many recordings are replayed at once.
const AT_ONCE: usize = 4;

/// Ends the process, naming the replay of `name`, its one, if it goes on past
/// `limit` from now, since Core never returns from a job that goes on for ever
/// without waiting.
#[expect(
    clippy::disallowed_methods,
    reason = "nothing but the time that passed tells a replay that never ends"
)]
#[expect(
    clippy::exit,
    reason = "the replay's own thread, which would return from main, is the one that hangs"
)]
fn limited(name: &str, limit: Duration) {
    let name = name.to_owned();
    thread::spawn(move || {
        thread::sleep(limit);
        // Written so as not to panic where whoever reads it has gone, which would
        // leave this process to go on for ever.
        let _ = writeln!(
            io::stdout(),
            "FAILED {name}: its replay ran past {} s: a job goes on for ever without waiting, or \
             the replay is too slow",
            limit.as_secs()
        );
        process::exit(1);
    });
}

/// How one of several replays ended.
#[derive(Debug, PartialEq, Eq)]
struct Ended {
    /// Whether it passed.
    passed: bool,
    /// All it said, to print.
    said: String,
}

impl Ended {
    /// The end of the replay of `name`, by a program that ran as `ran` says.
    fn of(name: &str, ran: io::Result<Output>) -> Self {
        let Output {
            status,
            stdout,
            stderr,
        } = match ran {
            Ok(ran) => ran,
            Err(error) => {
                let said = format!("FAILED {name}: its replay could not be run: {error}\n");
                return Self {
                    passed: false,
                    said,
                };
            }
        };
        let [out, errors] = [&stdout, &stderr].map(|bytes| String::from_utf8_lossy(bytes));
        let mut said = format!("{out}{errors}");
        // One that fails a check, or passes its limit, names itself; one that was
        // ended by another program may leave with the same code and say nothing.
        let named = status.code() == Some(1) && said.contains(&format!("FAILED {name}:"));
        if !status.success() && !named {
            said = format!("{said}FAILED {name}: its replay broke off: {status}\n");
        }
        Self {
            passed: status.success(),
            said,
        }
    }
}

/// Runs each of `replays`, a recording's name with the program that replays it
/// alone, [`AT_ONCE`] at a time, and tells `told` how each ended and how long it
/// took, in their order, each as soon as those before it are told.
fn apart(replays: Vec<(String, Command)>, mut told: impl FnMut(&str, Ended, Duration)) {
    let with_ends = replays.into_iter().map(|(name, command)| {
        let (ends, end) = mpsc::channel();
        ((command, ends), (name, end))
    });
    let (replays, ends): (Vec<_>, Vec<_>) = with_ends.unzip();
    let replays = Mutex::new(replays.into_iter());
    let next = || {
        let mut replays = replays.lock().unwrap_or_else(PoisonError::into_inner);
        replays.next()
    };
    thread::scope(|scope| {
        for _ in 0..AT_ONCE {
            scope.spawn(|| {
                while let Some((mut command, ends)) = next() {
                    let began = Instant::now();
                    // The ends are taken until each replay's is told.
                    let _ = ends.send((command.output(), began.elapsed()));
                }
            });
        }
        for (name, end) in ends {
            // Only a thread that panicked, which fails the scope, sends none.
            if let Ok((ran, took)) = end.recv() {
                told(&name, Ended::of(&name, ran), took);
            }
        }
    });
}

fn main() -> ExitCode {
    let mut arguments: Vec<String> = std::env::args().skip(1).collect();
    let checks = asked(&mut arguments);
    match run(&arguments, checks) {
        Ok(true) => ExitCode::SUCCESS,
        Ok(false) => ExitCode::FAILURE,
        Err(error) => {
            eprintln!("scenario replay: {error}");
            ExitCode::FAILURE
        }
    }
}

/// The checks `arguments` ask for, by [`CHECKS`], which is taken out of them.
fn asked(arguments: &mut Vec<String>) -> Checks {
    let given = arguments.len();
    arguments.retain(|argument| argument != CHECKS);
    if arguments.len() == given {
        Checks::Plain
    } else {
        Checks::Restores
    }
}

/// Does what `arguments` ask, by `checks`; whether all of it passed.
fn run(arguments: &[String], checks: Checks) -> Result<bool, String> {
    if let Some((first, rest)) = arguments.split_first()
        && first == "--check-dump"
    {
        let [folder] = rest else {
            return Err("--check-dump takes a dump's folder".to_owned());
        };
        return Ok(dump_replayed(folder, Path::new(folder), Asks::Shown));
    }
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let found = files::walk(&root).map_err(|problems| problems.join("\n"))?;
    match arguments.split_first() {
        Some((first, rest)) if first == "--keep" => {
            let keep = Keep::parse(rest)?;
            limited(&keep.name, LIMIT);
            keep.run(&found)
        }
        _ => replay_all(&found, arguments, checks),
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

/// Replays the recordings `names` names, or every scenario's, by `checks`: one
/// here, and several [`apart`]. Whether all passed. Of every scenario's, says how
/// long each took, which `cargo xtask ci` shows.
fn replay_all(found: &[Found], names: &[String], checks: Checks) -> Result<bool, String> {
    let every = names.is_empty();
    let chosen = chosen(found, names)?;
    for (name, why) in &chosen.awaiting {
        println!("{name}: awaiting its recording: {why}");
    }
    if let ([_], [recording]) = (names, chosen.replay.as_slice()) {
        return Ok(replay_one(recording, checks));
    }
    let program = std::env::current_exe().map_err(|error| error.to_string())?;
    let replays = chosen.replay.iter().map(|recording| {
        let mut replay = Command::new(&program);
        replay.arg(recording.name());
        if checks == Checks::Restores {
            replay.arg(CHECKS);
        }
        (recording.name(), replay)
    });
    let mut passed = true;
    apart(replays.collect(), |name, ended, took| {
        print!("{}", ended.said);
        passed &= ended.passed;
        if every {
            let (took, limit) = (took.as_millis(), LIMIT.as_millis());
            println!("replay time: {name}: {took} ms of {limit} ms");
        }
    });
    Ok(passed)
}

/// Replays `recording`, this process's one, by `checks`; whether it passed.
fn replay_one(recording: &Recorded, checks: Checks) -> bool {
    match recording {
        Recorded::Scenario { .. } => limited(&recording.name(), LIMIT),
        Recorded::Opened(path) if !is_dump(path) => print_files(path),
        Recorded::Opened(_) => {}
    }
    let passed = replayed(recording, checks);
    if !passed && let Some(again) = recording.again() {
        println!("{again}");
    }
    passed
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

/// Checks each Core of `recording` by `checks`, and a scenario's speech, and
/// prints what each did, under a heading for each Core where the recording was opened by its path or
/// holds more than one. Whether all passed.
fn replayed(recording: &Recorded, checks: Checks) -> bool {
    let (path, scenario) = match recording {
        Recorded::Scenario { found, path } => (path, Some(*found)),
        Recorded::Opened(path) => (path, None),
    };
    let name = recording.name();
    if is_dump(path) {
        return dump_replayed(&name, path, Asks::Passed(checks));
    }
    let database = database_of(path);
    let of = scenario.map_or(Of::Opened, |_| Of::Scenario);
    let checked = verbatim_recording_db::load(&database)
        .map_err(|error| format!("{}: {error}", database.display()))
        .and_then(|folder| {
            let said = scenario.is_none_or(|found| says_its_snapshot(found, &database, &folder));
            let checked = whole::check(folder, of, checks).map_err(|error| error.to_string())?;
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
        for reader in &part.not_run {
            println!("FAILED {name}: {reader}");
        }
        passed &= printed(&name, part.outcome) && part.not_run.is_empty();
    }
    passed
}

/// Whether `path` is a dump's folder: one holding a dump's record.
fn is_dump(path: &Path) -> bool {
    path.join(verbatim_recording::dump::DUMP_FILE).is_file()
}

/// What a dump's replay is asked to do beyond passing its checks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Asks {
    /// Nothing, its checks these.
    Passed(Checks),
    /// To show what a scenario's `check dump` asks (`--check-dump`), a restore of
    /// Core among it, and so checked by [`Checks::Restores`].
    Shown,
}

/// Checks the dump in `folder` and prints what it did; whether it passed.
fn dump_replayed(name: &str, folder: &Path, asks: Asks) -> bool {
    let checks = match asks {
        Asks::Passed(checks) => checks,
        Asks::Shown => Checks::Restores,
    };
    match whole::check_dump(folder, checks) {
        Ok(dump) => {
            let from = from(dump.checked.base);
            let Checked {
                generation,
                readers,
                ..
            } = &dump.checked;
            println!("Core {generation}, with {readers} readers, from {from}:");
            for reader in &dump.passed_over {
                println!("{reader}");
            }
            let failures = failures(&dump, asks);
            if let Ok(listed) = &dump.checked.outcome {
                print!("{} utterances", listed.utterances);
                if let Some(Restores {
                    core,
                    speech,
                    readers,
                }) = listed.restores
                {
                    print!(
                        ", Core restored {core} times, speech {speech} and the readers {readers}"
                    );
                }
                println!();
            }
            let passed = printed(name, dump.checked.outcome);
            for failure in &failures {
                println!("FAILED {name}: {failure}");
            }
            passed && failures.is_empty()
        }
        Err(error) => {
            println!("FAILED {name}: the dump does not load: {error}");
            false
        }
    }
}

/// What fails the dump `dump` beside its checks' outcome: each reader not
/// run, whatever the rest did, and what `asks` asks that it does not show.
fn failures(dump: &DumpChecked, asks: Asks) -> Vec<String> {
    let mut failures: Vec<String> = dump
        .checked
        .not_run
        .iter()
        .map(ToString::to_string)
        .collect();
    match asks {
        Asks::Passed(_) => {}
        Asks::Shown => failures.extend(dump.unshown().into_iter().map(str::to_owned)),
    }
    failures
}

/// Prints what one Core's replay listed, `outcome`; whether it passed.
fn printed(name: &str, outcome: Result<Listed, String>) -> bool {
    match outcome {
        Ok(Listed {
            departures, notes, ..
        }) => {
            println!(
                "{name}: same speech, no miss, {} departures, {} notes",
                departures.len(),
                notes.len()
            );
            for departure in &departures {
                println!("  {departure}");
            }
            for note in &notes {
                println!("  {note}");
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
        base,
        ..
    } = part;
    format!(
        "Core {generation}, with {readers} readers, from {}:",
        from(*base)
    )
}

/// Where Core's replay from `base` begins, in words.
fn from(base: Option<NonZeroU64>) -> String {
    base.map_or_else(
        || "Core's start".to_owned(),
        |base| format!("Core's root part at line {base}"),
    )
}

/// The scenarios awaiting a recording ([`awaited`]).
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
    /// Its scenario's name, or the path it was opened by.
    fn name(&self) -> String {
        match self {
            Self::Scenario { found, .. } => found.scenario.name.clone(),
            Self::Opened(path) => path.display().to_string(),
        }
    }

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
    /// Each scenario on the awaiting list, by name, with why it waits.
    awaiting: Vec<(String, String)>,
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
        let awaiting: Vec<_> = AWAITING.lines().filter_map(awaited).collect();
        return every(scenarios, &awaiting);
    }
    let replay = names
        .iter()
        .map(|name| {
            let path = Path::new(name);
            if path.is_file() || path.is_dir() {
                return Ok(Recorded::Opened(path.to_path_buf()));
            }
            let found = named(found, name)?;
            if is_dumped(found) {
                return Err(format!(
                    "{name} has no recording to replay: its check dump runs Verbatim traced; \
                     name the folder of a dump it made"
                ));
            }
            Ok(Recorded::Scenario {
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

/// Whether the scenario `found` ends `check dump`, and so runs Verbatim traced,
/// never recorded.
fn is_dumped(found: &Found) -> bool {
    found.scenario.check == Some(Check::Dump)
}

/// Every scenario of `scenarios`, each with its recording's path and
/// whether it has one, checked against the awaiting list `awaiting`: one
/// with a recording is replayed, and one with none is reported when it is
/// on the list; one with none off the list, one on the list with a
/// recording, and a line of the list that names no scenario or gives no
/// reason each fail. One that is never recorded ([`is_dumped`]) is left out, and fails with a recording
/// or on the list.
fn every<'a>(
    scenarios: Vec<(&'a Found, PathBuf, bool)>,
    awaiting: &[(&str, &str)],
) -> Result<Chosen<'a>, String> {
    let mut chosen = Chosen {
        replay: Vec::new(),
        awaiting: Vec::new(),
    };
    let mut problems = Vec::new();
    for (name, why) in awaiting {
        if why.is_empty() {
            problems.push(format!(
                "{name} is awaiting a recording for no reason given: write its line in \
                 awaiting-recording.txt as its name, a colon and why"
            ));
        }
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
        let listed = awaiting.iter().find(|(each, _)| each == name);
        if is_dumped(found) {
            if recorded || listed.is_some() {
                problems.push(format!(
                    "{name} is never recorded, since its check dump runs Verbatim traced: delete \
                     its recording and its line in awaiting-recording.txt"
                ));
            }
            continue;
        }
        match (recorded, listed) {
            (true, None) => chosen.replay.push(Recorded::Scenario { found, path }),
            (false, Some((_, why))) => chosen.awaiting.push((name.clone(), (*why).to_owned())),
            (false, None) => problems.push(format!(
                "{name} has no recording and is not awaiting one: record it with \
                 cargo xtask e2e {name} --keep-recording, or add it to awaiting-recording.txt with \
                 its reason"
            )),
            (true, Some(_)) => problems.push(format!(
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
    use std::io::{BufRead as _, BufReader};
    use std::num::{NonZeroU32, NonZeroU64};
    use std::path::PathBuf;
    use std::process::{Command, Stdio};
    use std::time::Duration;

    use verbatim_recording::ids::{LogId, ReaderRole};
    use verbatim_scenario::files::Found;
    use verbatim_scenario::scenario::Scenario;
    use verbatim_scenario_replay::checks::Restores;
    use verbatim_scenario_replay::dump::{NotRun, PassedOver, WhyNotRun, WhyPassedOver};
    use verbatim_scenario_replay::whole::{Checked, Checks, DumpChecked, Listed};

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

    /// The line of [`found`]'s second scenario on the awaiting list.
    const WAITING: (&str, &str) = ("waiting", "not recorded");

    /// [`found`]'s, the first with a recording and the second with none.
    fn scenarios(found: &[Found; 2]) -> Vec<(&Found, PathBuf, bool)> {
        let [recorded, waiting] = found;
        vec![(recorded, "r".into(), true), (waiting, "w".into(), false)]
    }

    /// `--checks` is taken from among a run's names, wherever it stands.
    #[test]
    fn the_checks_are_asked_for_anywhere_among_the_names() {
        let asked = |given: &[&str]| {
            let mut arguments: Vec<String> = given.iter().map(ToString::to_string).collect();
            let checks = super::asked(&mut arguments);
            (checks, arguments.join(" "))
        };
        assert_eq!(asked(&["a", "b"]), (Checks::Plain, "a b".to_owned()));
        for given in [["--checks", "a", "b"], ["a", "--checks", "b"]] {
            assert_eq!(asked(&given), (Checks::Restores, "a b".to_owned()));
        }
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
        let list = "# menu\nmenu: not recorded\nmenu_exit: after menu\n";
        assert_eq!(
            super::no_longer_awaiting(list, "menu"),
            "# menu\nmenu_exit: after menu\n"
        );
    }

    /// A scenario with a recording is replayed and one on the awaiting
    /// list is reported; one with none off the list, one listed with a
    /// recording, and a listed name that is no scenario or has no reason each
    /// fail.
    #[test]
    fn every_scenario_is_replayed_or_awaiting_its_recording() {
        let found = found();
        let scenarios = || scenarios(&found);
        let chosen = super::every(scenarios(), &[WAITING]).unwrap();
        let recorded = super::Recorded::Scenario {
            found: &found[0],
            path: "r".into(),
        };
        assert_eq!(chosen.replay, vec![recorded]);
        assert_eq!(
            chosen.awaiting,
            [("waiting".to_owned(), "not recorded".to_owned())]
        );
        let unlisted = super::every(scenarios(), &[]).unwrap_err();
        assert!(unlisted.contains("waiting has no recording"), "{unlisted}");
        let stale = super::every(scenarios(), &[WAITING, ("recorded", "stale")]).unwrap_err();
        assert!(stale.contains("recorded has a recording"), "{stale}");
        let unknown = super::every(scenarios(), &[WAITING, ("gone", "renamed")]).unwrap_err();
        assert!(unknown.contains("gone is awaiting"), "{unknown}");
        let unexplained = super::every(scenarios(), &[("waiting", "")]).unwrap_err();
        assert!(unexplained.contains("no reason"), "{unexplained}");
    }

    /// A reader the replay did not run fails a dump the rest of which passes,
    /// by name with its reason; one passed over does not; and a replay from
    /// Core's start fails only where a scenario's `check dump` asks.
    #[test]
    fn a_reader_not_run_fails_a_dump_the_rest_of_which_passes() {
        let reader = LogId::Reader {
            role: ReaderRole::Outpost,
            pid: NonZeroU32::MIN,
            generation: NonZeroU32::MIN,
            peer: NonZeroU64::MIN,
        };
        let mut dump = DumpChecked {
            checked: Checked {
                generation: NonZeroU32::MIN,
                readers: 2,
                base: NonZeroU64::new(90),
                not_run: Vec::new(),
                outcome: Ok(Listed {
                    departures: Vec::new(),
                    notes: Vec::new(),
                    utterances: 4,
                    restores: Some(Restores {
                        core: 3,
                        speech: 2,
                        readers: 1,
                    }),
                }),
            },
            passed_over: vec![PassedOver {
                reader,
                why: WhyPassedOver::NotListed,
            }],
        };
        let failures = super::failures;
        assert_eq!(failures(&dump, super::Asks::Shown), Vec::<String>::new());
        dump.checked.not_run = vec![NotRun {
            reader,
            why: WhyNotRun::NotCopied("access denied".to_owned()),
        }];
        let not_run = format!("{reader} was not run: its section was not copied: access denied");
        let plain = super::Asks::Passed(Checks::Plain);
        for asks in [plain, super::Asks::Shown] {
            assert_eq!(failures(&dump, asks), [not_run.as_str()], "{asks:?}");
        }
        dump.checked.not_run.clear();
        dump.checked.base = None;
        assert_eq!(failures(&dump, plain), Vec::<String>::new());
        let shown = failures(&dump, super::Asks::Shown);
        assert!(shown[0].contains("did not wrap"), "{shown:?}");
    }

    /// A scenario that ends `check dump` is never recorded, so a run of every
    /// scenario neither replays it nor asks for its recording; one with a
    /// recording or on the awaiting list fails, and one asked for by name
    /// says what to replay instead.
    #[test]
    fn a_scenario_that_ends_check_dump_is_never_asked_for_a_recording() {
        let dumped = Found {
            scenario: Scenario::parse(
                "dumped",
                "reference none a test\nfixture text-box text=\"a\"\n\nbody\npress a\n  until handled\ncheck dump\n",
            )
            .unwrap(),
            beside: PathBuf::new(),
        };
        let every = |recorded, awaiting: &[(&str, &str)]| {
            super::every(vec![(&dumped, "d".into(), recorded)], awaiting)
        };
        let chosen = every(false, &[]).unwrap();
        assert_eq!(chosen.replay, vec![]);
        assert_eq!(chosen.awaiting, []);
        for refused in [every(true, &[]), every(false, &[("dumped", "never")])] {
            let refused = refused.unwrap_err();
            assert!(refused.contains("dumped is never recorded"), "{refused}");
        }
        let named = super::chosen(std::slice::from_ref(&dumped), &["dumped".to_owned()]);
        let refused = named.unwrap_err();
        assert!(refused.contains("no recording to replay"), "{refused}");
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
        let chosen = super::every(scenarios(&found), &[WAITING]).unwrap();
        assert_eq!(
            chosen.replay[0].again().unwrap(),
            "record it again with: cargo xtask e2e recorded --keep-recording"
        );
    }

    /// Each line of the committed list that is no comment names a scenario and
    /// why it waits.
    #[test]
    fn the_awaiting_list_reads_names_and_reasons_without_its_comments() {
        assert_eq!(super::awaited("# a: b"), None);
        assert_eq!(super::awaited(" "), None);
        assert_eq!(super::awaited("a: b: c"), Some(("a", "b: c")));
        assert_eq!(super::awaited("a"), Some(("a", "")));
        for (name, why) in super::AWAITING.lines().filter_map(super::awaited) {
            assert!(!name.contains(' ') && !why.is_empty(), "{name}: {why}");
        }
    }

    /// The variable that has [`one_of_several`] stand for the replay it names.
    const REPLAYS: &str = "VERBATIM_TEST_REPLAYS";

    /// Not a test of its own: what one of several replays does, by its name, where
    /// [`apart`](super::apart)'s test runs it.
    #[test]
    fn one_of_several() {
        let Ok(name) = std::env::var(REPLAYS) else {
            return;
        };
        match name.as_str() {
            "hangs" => {
                println!("{HANGING}");
                super::limited(&name, Duration::from_millis(50));
                // What never comes: long past the limit, and not for ever, should
                // the limit fail.
                let (_held, never) = std::sync::mpsc::channel::<()>();
                let _ = never.recv_timeout(Duration::from_secs(10));
            }
            "panics" => panic!("a defect in a replay"),
            "is ended" => std::process::exit(1),
            _ => println!("{name}: same speech"),
        }
    }

    /// What [`one_of_several`] says as it hangs.
    const HANGING: &str = "it hangs";

    /// The program that runs [`one_of_several`] as `name`.
    fn one(name: &str) -> Command {
        let mut replay = Command::new(std::env::current_exe().unwrap());
        replay.args(["--exact", "tests::one_of_several", "--nocapture"]);
        replay.env(REPLAYS, name);
        replay
    }

    /// A replay that hangs ends at its limit though nothing reads what it says any
    /// more, as where the program that ran it was ended.
    #[test]
    fn a_hung_replay_whose_reader_has_gone_ends_at_its_limit() {
        let mut hung = one("hangs").stdout(Stdio::piped()).spawn().unwrap();
        let mut said = BufReader::new(hung.stdout.take().unwrap()).lines();
        assert!(said.any(|line| line.unwrap().contains(HANGING)));
        drop(said);
        assert_eq!(hung.wait().unwrap().code(), Some(1));
    }

    /// Of several replays, one that hangs past its limit, one that panics and one
    /// that another program ends each fail by name, with what they said, and the
    /// others are still told, all in the order they were asked for, though more than
    /// run at once come after.
    #[test]
    fn a_hang_or_a_panic_in_one_replay_is_named_and_the_others_are_told() {
        let names = ["hangs", "first", "panics", "is ended", "second", "third"];
        let replays = names.map(|name| (name.to_owned(), one(name)));
        let mut told = Vec::new();
        super::apart(replays.into(), |name, ended, _| {
            let said = match name {
                "hangs" => "FAILED hangs: its replay ran past",
                "panics" => "FAILED panics: its replay broke off",
                "is ended" => "FAILED is ended: its replay broke off",
                _ => "same speech",
            };
            assert!(ended.said.contains(said), "{name}: {ended:?}");
            assert_eq!(ended.passed, said == "same speech", "{name}: {ended:?}");
            if name == "panics" {
                assert!(ended.said.contains("a defect in a replay"), "{ended:?}");
            }
            told.push(name.to_owned());
        });
        assert_eq!(told, names);
        let missing = std::io::Error::from(std::io::ErrorKind::NotFound);
        let missing = super::Ended::of("missing", Err(missing));
        assert!(!missing.passed && missing.said.contains("FAILED missing: "));
    }
}
