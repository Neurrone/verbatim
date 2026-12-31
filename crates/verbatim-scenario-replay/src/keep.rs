//! Whether a recorded run of a scenario may be kept as the scenario's
//! recording (`books/dev/src/explanation/design/recording.md`, "Keeping
//! a recording for a scenario"): [`refusals`] names each reason it may not, and there is no other
//! way to keep one.
//!
//! Limits (Claude, 2026-12-22):
//!
//! - An utterance queued after the idle report that ends a step, and before the next
//!   step's marker, belongs to the earlier step here and to the next one live, so such a
//!   recording is refused.
//! - The header's commit says nothing of uncommitted changes, so a recording made from
//!   a changed working tree is kept as its commit's.
//! - The live run's `check exit-code` and `check traced` have no counterpart here: only a
//!   run that passed them is given to be kept.

use std::fmt::{self, Display};
use std::path::{Path, PathBuf};

use verbatim_recording::account::Account;
use verbatim_recording::finalize::Told;
use verbatim_recording::ids::LogId;
use verbatim_recording::line::{Header, Kind, Origin, Profile, StopWhy};
use verbatim_recording::load::{Ending, Folder};
use verbatim_recording::markers::PlacedMarker;
use verbatim_recording_db::DATABASE;
use verbatim_scenario::files::{self, Found};
use verbatim_scenario::scenario::{Check, Scenario};
use verbatim_scenario::speech::{Expected, Steps};
use verbatim_test_temp::not_run::not_run;

use crate::heard::{Unheard, held_to};
use crate::recording::{Process, Role};
use crate::whole::{self, Checked, Checks, Of};

/// The name of the recording process's account in its folder.
const ACCOUNT: &str = "recorder.jsonl";

/// A build, as a recording's header names it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Build {
    /// Its commit.
    pub commit: String,
    /// Its profile.
    pub profile: Profile,
}

impl Build {
    /// The one that `header`'s log names.
    #[must_use]
    pub fn of(header: &Header) -> Self {
        Self {
            commit: header.commit.clone(),
            profile: header.profile,
        }
    }

    /// This one.
    #[must_use]
    pub fn this() -> Self {
        Self {
            commit: env!("VERBATIM_COMMIT").to_owned(),
            profile: if cfg!(debug_assertions) {
                Profile::Debug
            } else {
                Profile::Release
            },
        }
    }
}

/// Why a recording is not kept, naming what to look at.
#[derive(Clone, Debug, PartialEq)]
pub enum Refusal {
    /// The folder holds no sealed recording that loads, with why.
    Unsealed(String),
    /// Something its account or its list of files names.
    Account(String),
    /// This build, first, did not make this log, whose build is second.
    OtherBuild(LogId, Build, Build),
    /// This log does not reach its process's end.
    Cut(LogId),
    /// This log could not be written further, with the error.
    Stopped(LogId, String),
    /// This log says that its process quit, and the thread that says so did not
    /// end its loop, which it does first.
    Unended(LogId),
    /// This log says that its process quit, and its speech's thread, which has
    /// lines, did not end its loop: what the replay's does past them would be a
    /// note alone.
    SpeechUnended(LogId),
    /// Lines are missing from this log, before the line of this number.
    Lost(LogId, u64, u64),
    /// This log, of a process another names, or the guardian's, is not held.
    Unlogged(LogId),
    /// Its Cores cannot be told apart, with why.
    Unsplit(String),
    /// The Core of this generation does not replay as recorded.
    Differs(u32, String),
    /// Its speech is not the scenario's.
    Speech(Unheard),
}

impl Display for Refusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsealed(why) => write!(f, "it is no sealed recording: {why}"),
            Self::Account(problem) => f.write_str(problem),
            Self::OtherBuild(log, this, made) => write!(
                f,
                "{log} was made by the {:?} build of {}, and this is the {:?} build of {}",
                made.profile, made.commit, this.profile, this.commit
            ),
            Self::Cut(log) => write!(f, "{log} is cut before its process's end"),
            Self::Stopped(log, why) => write!(f, "{log} could not be written further: {why}"),
            Self::Unended(log) => {
                write!(f, "{log} says that it quit, but not that its loop was over")
            }
            Self::SpeechUnended(log) => write!(
                f,
                "{log} says that it quit, but not that its speech's thread was over"
            ),
            Self::Lost(log, n, lost) => write!(f, "{log}, line {n}: {lost} lines lost before it"),
            Self::Unlogged(log) => write!(f, "it holds no log of {log}"),
            Self::Unsplit(why) => f.write_str(why),
            Self::Differs(core, why) => write!(f, "Core {core} does not replay: {why}"),
            Self::Speech(why) => write!(f, "its speech: {why}"),
        }
    }
}

/// A sealed recording that may be kept.
#[derive(Clone, Debug)]
pub struct Candidate {
    /// What its account and its list of files name as wrong.
    pub problems: Vec<String>,
    /// Its logs.
    pub folder: Folder,
    /// Its runner's markers.
    pub markers: Vec<PlacedMarker>,
}

impl Candidate {
    /// The recording sealed in `folder`, recorded with no video.
    ///
    /// # Errors
    ///
    /// [`Refusal::Unsealed`], when it holds none that loads.
    pub fn load(folder: &Path) -> Result<Self, Refusal> {
        let database = folder.join(DATABASE);
        let unsealed =
            |error: &dyn Display| Refusal::Unsealed(format!("{}: {error}", database.display()));
        let logs = verbatim_recording_db::load(&database).map_err(|error| unsealed(&error))?;
        let markers =
            verbatim_recording_db::markers(&database).map_err(|error| unsealed(&error))?;
        let mut problems = verbatim_recording_db::files(&database)
            .map_err(|error| unsealed(&error))?
            .wrong();
        let account = std::fs::read(folder.join(ACCOUNT))
            .map_err(|error| error.to_string())
            .and_then(|bytes| {
                serde_json::from_slice::<Account>(&bytes).map_err(|error| error.to_string())
            });
        match account {
            Ok(account) => problems.extend(account.problems(false)),
            Err(error) => problems.push(format!("{ACCOUNT} does not read back: {error}")),
        }
        Ok(Self {
            problems,
            folder: logs,
            markers,
        })
    }
}

/// Every reason `candidate`, a recorded run of `scenario`, whose snapshot is
/// `snapshot`, may not be kept by the build `this`; none when it may.
#[must_use]
pub fn refusals(
    candidate: &Candidate,
    this: &Build,
    scenario: &Scenario,
    snapshot: Option<Steps<Expected>>,
) -> Vec<Refusal> {
    let Candidate {
        problems,
        folder,
        markers,
    } = candidate;
    let mut refused: Vec<Refusal> = problems.iter().cloned().map(Refusal::Account).collect();
    refused.extend(broken(folder, this));
    refused.extend(unlogged(folder));
    refused.extend(replayed(folder));
    let speech = held_to(folder, markers, scenario, snapshot);
    refused.extend(speech.err().map(Refusal::Speech));
    refused
}

/// What of `folder` another build made, or is not whole.
fn broken(folder: &Folder, this: &Build) -> Vec<Refusal> {
    let mut refused = Vec::new();
    for log in &folder.logs {
        let made = Build::of(&log.header);
        if made != *this {
            refused.push(Refusal::OtherBuild(log.id, this.clone(), made));
        }
        let cut =
            |line: &verbatim_recording::load::Numbered| matches!(line.line.kind, Kind::Cut(_));
        if !matches!(log.ending, Ending::Finalized { .. }) || log.lines.iter().any(cut) {
            refused.push(Refusal::Cut(log.id));
        }
        let mut over = Vec::new();
        let mut quit = false;
        for numbered in &log.lines {
            let n = numbered.n.get();
            let kind = &numbered.line.kind;
            if matches!(kind, Kind::Over(_)) {
                over.push(numbered.line.th);
            }
            if matches!(kind, Kind::Stopped(stopped) if stopped.why == StopWhy::Quit) {
                quit = true;
                // The guardian has no such loop.
                if log.id != LogId::Guardian && !over.contains(&numbered.line.th) {
                    refused.push(Refusal::Unended(log.id));
                }
            }
            if let Kind::Gap(gap) = kind {
                refused.push(Refusal::Lost(log.id, n, gap.lost.get()));
            }
            if let Kind::Stopped(stopped) = kind
                && let StopWhy::Failed(why) = &stopped.why
            {
                refused.push(Refusal::Stopped(log.id, why.clone()));
            }
        }
        let speech = Process::of(log.clone()).thread_as(Role::Speech);
        if quit && speech.is_some_and(|speech| !over.contains(&Origin::Thread(speech))) {
            refused.push(Refusal::SpeechUnended(log.id));
        }
    }
    refused
}

/// Each process `folder`'s logs say was started that has no log in it. A
/// reader with none would be replayed from what Core received of it, with
/// nothing listed.
fn unlogged(folder: &Folder) -> impl Iterator<Item = Refusal> {
    let missing = |id: &LogId| !folder.logs.iter().any(|log| log.id == *id);
    let told = Told::of(folder.logs.iter());
    let missing: Vec<LogId> = told.started().filter(missing).collect();
    missing.into_iter().map(Refusal::Unlogged)
}

/// Where `folder`'s Cores do not replay exactly.
fn replayed(folder: &Folder) -> Vec<Refusal> {
    let checked = match whole::check(folder.clone(), Of::Scenario, Checks::Restores) {
        Ok(checked) => checked,
        Err(unsplit) => return vec![Refusal::Unsplit(unsplit.to_string())],
    };
    let mut refused = Vec::new();
    for part in checked {
        let Checked {
            generation,
            outcome,
            not_run,
            ..
        } = part;
        let core = generation.get();
        let unrun = not_run.iter().map(ToString::to_string);
        refused.extend(unrun.map(|why| Refusal::Differs(core, why)));
        refused.extend(outcome.err().map(|why| Refusal::Differs(core, why)));
    }
    refused
}

/// The scenarios awaiting a recording ([`awaited`]).
pub const AWAITING: &str = include_str!("../awaiting-recording.txt");

/// The recording that a test reads of the scenario whose folder is `folder`,
/// under Core's features ([`files::CORE_FEATURES`]). None, the test then being listed as not run
/// ([`not_run`]), only while the scenario is awaiting one: the test runs again by
/// itself once the recording is made.
///
/// # Panics
///
/// When there is no such scenario, and when there is no recording and the
/// scenario is not on the list.
#[must_use]
pub fn committed(folder: &str) -> Option<PathBuf> {
    let path = scenario_folder(folder).join(DATABASE);
    if path.exists() {
        return Some(path);
    }
    let name = folder.rsplit('/').next().unwrap_or(folder);
    let why = why_awaited(name);
    not_run(&format!("{name} is awaiting its recording: {why}"));
    None
}

/// The folder `folder` of a scenario under Core's features. The scenario's file
/// is asked for, not the folder, which a scenario that produced nothing yet has
/// not: a wrong place would otherwise read as a recording still awaited.
fn scenario_folder(folder: &str) -> PathBuf {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(files::CORE_FEATURES)
        .join(folder);
    let scenario = path.with_extension("scenario");
    assert!(scenario.is_file(), "no scenario {}", scenario.display());
    path
}

/// Every scenario's recording, for a test that reads them all. None, the test then
/// being listed as not run, while all are awaited.
///
/// # Panics
///
/// When a scenario that is recorded has none and is not on the list.
// Only tests read it.
#[allow(clippy::panic)]
#[must_use]
pub fn every_committed() -> Option<Vec<PathBuf>> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
    let mut found = files::walk(&root).unwrap_or_else(|problems| panic!("{problems:?}"));
    found.retain(|found| !is_dumped(found));
    let mut recordings = Vec::new();
    for found in &found {
        let path = found.folder().join(DATABASE);
        if path.exists() {
            recordings.push(path);
        } else {
            why_awaited(&found.scenario.name);
        }
    }
    if recordings.is_empty() {
        not_run("every scenario is awaiting its recording");
        return None;
    }
    Some(recordings)
}

/// Why the scenario `name`, which has no recording, awaits one.
// Only tests read it.
#[allow(clippy::panic)]
fn why_awaited(name: &str) -> &'static str {
    let mut waiting = AWAITING.lines().filter_map(awaited);
    let waits = waiting.find(|(waits, _)| *waits == name);
    let (_, why) = waits.unwrap_or_else(|| panic!("{name} has no recording and awaits none"));
    why
}

/// Whether the scenario `found` ends `check dump`, and so runs Verbatim traced,
/// never recorded.
#[must_use]
pub fn is_dumped(found: &Found) -> bool {
    found.scenario.check == Some(Check::Dump)
}

/// The scenario that `line` of `awaiting-recording.txt` names and why it
/// waits, none given being empty; none for a comment's line or a blank one.
#[must_use]
pub fn awaited(line: &str) -> Option<(&str, &str)> {
    let line = line.trim();
    if line.is_empty() || line.starts_with('#') {
        return None;
    }
    let (name, why) = line.split_once(':').unwrap_or((line, ""));
    Some((name.trim(), why.trim()))
}

/// `list`, the text of `awaiting-recording.txt`, without the line of
/// `scenario`.
#[must_use]
pub fn no_longer_awaiting(list: &str, scenario: &str) -> String {
    list.split_inclusive('\n')
        .filter(|line| awaited(line).is_none_or(|(name, _)| name != scenario))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[should_panic(expected = "no scenario")]
    fn a_scenario_that_does_not_exist_is_refused() {
        scenario_folder("focus/scenarios/no_such_scenario");
    }

    /// A folder with no sealed recording is refused.
    #[test]
    fn a_folder_with_no_sealed_recording_is_not_kept() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR"));
        let refused = Candidate::load(folder).expect_err("it holds none");
        assert!(matches!(refused, Refusal::Unsealed(_)), "{refused}");
    }

    /// Keeping a scenario's recording takes its own line from the awaiting
    /// list, and no other.
    #[test]
    fn a_kept_scenario_no_longer_awaits_its_recording() {
        let list = "# menu\nmenu: not recorded\nmenu_exit: after menu\n";
        assert_eq!(
            no_longer_awaiting(list, "menu"),
            "# menu\nmenu_exit: after menu\n"
        );
    }

    /// Each line of the committed list that is no comment names a scenario and
    /// why it waits.
    #[test]
    fn the_awaiting_list_reads_names_and_reasons_without_its_comments() {
        assert_eq!(awaited("# a: b"), None);
        assert_eq!(awaited(" "), None);
        assert_eq!(awaited("a: b: c"), Some(("a", "b: c")));
        assert_eq!(awaited("a"), Some(("a", "")));
        for (name, why) in AWAITING.lines().filter_map(awaited) {
            assert!(!name.contains(' ') && !why.is_empty(), "{name}: {why}");
        }
    }
}
