//! Whether a recorded run of a scenario may be kept as the scenario's
//! recording (`docs/design/recording-from-a-running-verbatim.md`, "The
//! runner"): [`refusals`] names each reason it may not, and there is no other
//! way to keep one.

use std::fmt::{self, Display};
use std::path::Path;

use serde::Deserialize;
use verbatim_recording::account::Account;
use verbatim_recording::ids::LogId;
use verbatim_recording::line::{GenerationLine, Json, Kind, Profile, StopWhy};
use verbatim_recording::load::{Ending, Folder};
use verbatim_recording::markers::PlacedMarker;
use verbatim_recording_db::DATABASE;
use verbatim_scenario::scenario::Scenario;
use verbatim_scenario::speech::{Expected, Steps};

use crate::core::launched;
use crate::heard::{Unheard, held_to};
use crate::judge::{Excuse, Past};
use crate::recording::{ReaderThread, Role, hand_of};
use crate::whole::{self, Checked, Listed};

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
    /// Lines are missing from this log, before the line of this number.
    Lost(LogId, u64, u64),
    /// Records of sound are missing before the line of this number, so many.
    SoundLost(LogId, u64, u64),
    /// The line of this number does not say how many records of sound were
    /// lost before it, with why.
    SoundUnsaid(LogId, u64, String),
    /// It holds no log of the guardian's.
    NoGuardian,
    /// This Core, by its generation and process id, has no log.
    CoreUnlogged(u32, u32),
    /// This Core launched a child, at the line of this number, that has no
    /// log: what it was and its process id.
    ChildUnlogged(LogId, u64, String),
    /// Its Cores cannot be told apart, with why.
    Unsplit(String),
    /// The Core of this generation does not replay as recorded.
    Differs(u32, String),
    /// The replay of the Core of this generation departs so.
    Departs(u32, String),
    /// The replay of the Core of this generation was excused this, which is
    /// not the one thing a kept recording may leave open.
    Excused(u32, Box<Excuse>),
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
            Self::Lost(log, n, lost) => write!(f, "{log}, line {n}: {lost} lines lost before it"),
            Self::SoundLost(log, n, lost) => {
                write!(f, "{log}, line {n}: {lost} records of sound lost before it")
            }
            Self::SoundUnsaid(log, n, why) => write!(
                f,
                "{log}, line {n}: it does not say how many records of sound were lost before it: {why}"
            ),
            Self::NoGuardian => f.write_str("it holds no log of the guardian's"),
            Self::CoreUnlogged(generation, pid) => {
                write!(f, "Core {generation}, process {pid}, has no log")
            }
            Self::ChildUnlogged(core, n, child) => {
                write!(f, "{child}, launched at {core}, line {n}, has no log")
            }
            Self::Unsplit(why) => f.write_str(why),
            Self::Differs(core, why) => write!(f, "Core {core} does not replay: {why}"),
            Self::Departs(core, departure) => write!(f, "Core {core}: {departure}"),
            Self::Excused(core, excuse) => write!(f, "Core {core}: {excuse}"),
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
        let made = Build {
            commit: log.header.commit.clone(),
            profile: log.header.profile,
        };
        if made != *this {
            refused.push(Refusal::OtherBuild(log.id, this.clone(), made));
        }
        let cut =
            |line: &verbatim_recording::load::Numbered| matches!(line.line.kind, Kind::Cut(_));
        if !matches!(log.ending, Ending::Finalized { .. }) || log.lines.iter().any(cut) {
            refused.push(Refusal::Cut(log.id));
        }
        for numbered in &log.lines {
            let n = numbered.n.get();
            let kind = &numbered.line.kind;
            if let Kind::Gap(gap) = kind {
                refused.push(Refusal::Lost(log.id, n, gap.lost.get()));
            }
            if let Kind::Stopped(stopped) = kind
                && let StopWhy::Failed(why) = &stopped.why
            {
                refused.push(Refusal::Stopped(log.id, why.clone()));
            }
            let Some(sound) = sound_of(kind) else {
                continue;
            };
            match serde_json::from_str::<Dropped>(sound.text()) {
                Ok(Dropped { dropped_before: 0 }) => {}
                Ok(Dropped { dropped_before }) => {
                    refused.push(Refusal::SoundLost(log.id, n, dropped_before));
                }
                Err(error) => refused.push(Refusal::SoundUnsaid(log.id, n, error.to_string())),
            }
        }
    }
    refused
}

/// What a line of the audio thread's says of its ring: a pass's inputs, or an
/// opened device's item.
fn sound_of(kind: &Kind) -> Option<&Json> {
    if let Kind::Pass(pass) = kind {
        return Some(&pass.inputs);
    }
    if let Kind::Device(device) = kind
        && device.what == "open"
    {
        return Some(&device.item);
    }
    None
}

/// What a line of the audio thread's ring says it lost.
#[derive(Deserialize)]
struct Dropped {
    dropped_before: u64,
}

/// Each process `folder`'s logs say was started that has no log in it: the
/// guardian, each Core the guardian started, and each child a Core launched. A
/// reader with none would be replayed from what Core received of it, with
/// nothing listed.
fn unlogged(folder: &Folder) -> Vec<Refusal> {
    let mut refused = Vec::new();
    let logged = |wanted: &dyn Fn(&LogId) -> bool| folder.logs.iter().any(|log| wanted(&log.id));
    if !logged(&|id| *id == LogId::Guardian) {
        refused.push(Refusal::NoGuardian);
    }
    for log in &folder.logs {
        for numbered in &log.lines {
            if let Kind::Generation(GenerationLine::Start {
                n: started, pid, ..
            }) = &numbered.line.kind
            {
                let core = LogId::Core {
                    pid: *pid,
                    generation: *started,
                };
                if !logged(&|id| *id == core) {
                    refused.push(Refusal::CoreUnlogged(started.get(), pid.get()));
                }
            }
            let LogId::Core { generation, .. } = log.id else {
                continue;
            };
            let Some((launch, child)) = hand_of(&numbered.line.kind).and_then(launched) else {
                continue;
            };
            let its = |id: &LogId| {
                matches!(id, LogId::Reader { generation: of, peer, pid, .. }
                    if *of == generation && *peer == launch.0.0 && pid.get() == u32::from(child.pid))
            };
            if !logged(&its) {
                refused.push(Refusal::ChildUnlogged(
                    log.id,
                    numbered.n.get(),
                    format!(
                        "{:?} {}, process {}",
                        child.kind,
                        launch.0.0,
                        u32::from(child.pid)
                    ),
                ));
            }
        }
    }
    refused
}

/// Where `folder`'s Cores do not replay exactly.
fn replayed(folder: &Folder) -> Vec<Refusal> {
    let checked = match whole::check(folder.clone()) {
        Ok(checked) => checked,
        Err(unsplit) => return vec![Refusal::Unsplit(unsplit.to_string())],
    };
    let mut refused = Vec::new();
    for part in checked {
        let Checked {
            generation,
            outcome,
            ..
        } = part;
        let core = generation.get();
        match outcome {
            Ok(Listed {
                departures,
                excused,
            }) => {
                refused.extend(
                    departures
                        .into_iter()
                        .map(|each| Refusal::Departs(core, each)),
                );
                let excused = excused.into_iter().filter(|each| !may_be_open(each));
                refused.extend(excused.map(|each| Refusal::Excused(core, Box::new(each))));
            }
            Err(why) => refused.push(Refusal::Differs(core, why)),
        }
    }
    refused
}

/// Whether a kept recording may leave `excuse` open: only a call that never
/// returned, in the last turn of a reader's worker, registration or callback
/// thread, since a reader that quits ends those in whatever call they are in.
fn may_be_open(excuse: &Excuse) -> bool {
    let thread = match excuse.role {
        Role::Reader(thread) => thread,
        Role::Core | Role::World => return false,
    };
    let ended_in_calls = match thread {
        ReaderThread::Worker(_) | ReaderThread::Registration | ReaderThread::Callbacks => true,
        ReaderThread::Root => false,
    };
    ended_in_calls && excuse.past == Past::Call
}

/// `list`, the text of `awaiting-recording.txt`, without the line of
/// `scenario`.
#[must_use]
pub fn no_longer_awaiting(list: &str, scenario: &str) -> String {
    list.split_inclusive('\n')
        .filter(|line| line.trim() != scenario)
        .collect()
}

#[cfg(test)]
mod tests {
    use std::num::NonZeroU32;

    use super::*;
    use crate::judge::Lack;

    /// The one thing left open is a call that never returned in a thread a
    /// reader ends inside its calls: not in Core's or a reader's root, not
    /// past a last line or a panic, and not a thread the replay does not run.
    #[test]
    fn only_a_call_a_reader_ended_inside_may_be_open() {
        let reader = |thread| Role::Reader(thread);
        let ended_in_calls = [
            reader(ReaderThread::Worker(1)),
            reader(ReaderThread::Registration),
            reader(ReaderThread::Callbacks),
        ];
        let others = [Role::Core, Role::World, reader(ReaderThread::Root)];
        for role in ended_in_calls.into_iter().chain(others) {
            for past in [Past::Call, Past::LastLine, Past::Panic] {
                let excuse = Excuse {
                    log: LogId::Core {
                        pid: NonZeroU32::MIN,
                        generation: NonZeroU32::MIN,
                    },
                    role,
                    past,
                    lack: Lack::Clock,
                };
                assert_eq!(
                    may_be_open(&excuse),
                    ended_in_calls.contains(&role) && past == Past::Call,
                    "{role:?} {past:?}"
                );
            }
        }
    }
}
