//! Following a folder's logs as they grow ([`Following`]), and finishing it. One sealed already has the files its database holds
//! deleted, and no log of it is read. In any other, each log's process is
//! parsed as ended, running or unknown; the running waited for until one
//! deadline; each ended log read once, from where the following left it, and written
//! into the database as it is read, none of its lines kept; each given its last lines once all are read, since
//! others' logs hold its exit code; and the folder
//! sealed once every log is in and the video is joined, since the seal lists
//! the video. The account is written into the token and renamed
//! `recorder.jsonl`.

use std::collections::{BTreeMap, BTreeSet};
use std::io::Error;
use std::num::NonZeroU32;
use std::path::Path;
use std::time::{Duration, Instant};

use verbatim_log::{self as log, Category};
use verbatim_process::ExitRead;
use verbatim_process::guardian::job::ProcessHandle;
use verbatim_recording::account::{
    ACCOUNT, Account, By, Join, LeftOver, LogOutcome, Logs, Outcome, Seal, Sealed,
};
use verbatim_recording::copying::{LOGS, Rest, rest_file};
use verbatim_recording::extra::Extra;
use verbatim_recording::finalize::{Told, last_lines};
use verbatim_recording::ids::LogId;
use verbatim_recording::line::Exit;
use verbatim_recording::load::{
    FramesLog, LoadError, LogReader, LogsFolder, Piece, frames_logs, process_of,
};
use verbatim_recording_db::{FolderState, SealFolderError, SealedFolder, Sealing, Unsealed};
use verbatim_win32::process::Live;
use verbatim_win32::token::Token;
use verbatim_windows_calls::ended::{RunState, run_state};

/// A log's process, as an open by its id finds it.
#[derive(Debug)]
enum ProcessState {
    /// No process has the id, one made later has it, or it has exited.
    Ended,
    /// It runs: its handle, to wait on.
    Running(ProcessHandle),
    /// Whether it has ended could not be read. Verbatim's own processes can be,
    /// by the guardian's recording process; a process of another account that has
    /// the id now cannot.
    Unknown(String),
}

/// Parses the state of the process `pid`, created at `created`, by the one
/// rule for "ended" ([`run_state`]). Its calls write no line, as this process has no
/// recorder.
fn probe(pid: NonZeroU32, created: u64) -> ProcessState {
    let pid = pid.into();
    let Ok(state) = run_state(&mut Live, pid, created);
    match state {
        RunState::Runs(process) => ProcessState::Running(process.into()),
        RunState::Ended => ProcessState::Ended,
        RunState::Refused => {
            ProcessState::Unknown("Windows does not let this program open its process".to_owned())
        }
        RunState::Failed(code) => ProcessState::Unknown(format!(
            "whether it has ended is unread: {}",
            Error::from_raw_os_error(code)
        )),
    }
}

/// What finalizing does with a log whose process still runs.
#[derive(Clone, Copy, Debug)]
pub enum Running {
    /// Waits for it until this instant.
    WaitUntil(Instant),
    /// Refuses the whole folder: the finalize command's.
    Refuse,
    /// Finalizes it: the recording was stopped, and its files say where.
    Stopped,
}

/// How the guardian's own exit is learnt: from its handle while the
/// recording process holds it, else from no log.
pub enum GuardianExit<'a> {
    /// The recording process holds the guardian's handle.
    Held(&'a ProcessHandle),
    /// The finalize command, which holds none.
    NotHeld,
}

/// A folder's logs, each finalized or left, before the seal.
pub struct Finalized {
    /// Each log's outcome.
    logs: Vec<LogOutcome>,
    /// Whether every log was finalized, or not recorded.
    all: bool,
    /// The folder's database, holding the logs finalized, or why it could not be
    /// written.
    sealing: Result<Box<Sealing>, SealFolderError>,
}

/// A folder ready to be finished ([`finish`]).
pub enum Ready {
    /// An earlier finisher sealed it: none of its logs is read.
    Sealed(SealedFolder),
    /// It is not sealed: its logs finalized, or why they were not.
    Unsealed(Unsealed, Result<Finalized, String>),
}

/// Reads whether `folder` is sealed, and finalizes the logs of one that is
/// not ([`finalize_logs`]).
///
/// # Errors
///
/// Whether it is sealed cannot be read.
pub fn finalize_folder(
    folder: &Path,
    guardian: &GuardianExit<'_>,
    running: Running,
) -> Result<Ready, String> {
    match FolderState::of(folder) {
        Ok(FolderState::Sealed(sealed)) => Ok(Ready::Sealed(sealed)),
        Ok(FolderState::Unsealed(unsealed)) => {
            Ok(Following::begin(unsealed).finish(guardian, running))
        }
        Err(error) => Err(format!(
            "whether {} is sealed could not be read: {error}. It keeps every file. Once it can be read, run verbatim-recorder --finalize on it",
            folder.display()
        )),
    }
}

/// How much of a log one look reads before it asks whether the recording has ended.
const PIECE: u64 = 1 << 20;

/// A folder's logs, read into its database: as they grow while it records
/// ([`Following::look`]), and to their ends ([`Following::finish`]), which is all that
/// a folder nobody followed needs. This holds how far each was read, and nothing
/// else does.
pub struct Following {
    unsealed: Unsealed,
    /// The folder's database, or why it could not be written.
    sealing: Result<Sealing, SealFolderError>,
    /// Each log a look has found, with what it told so far.
    logs: BTreeMap<LogId, (LogReader, Told)>,
}

/// Takes a log's next piece: `told` what it tells, `sealing` itself.
fn piece(told: &mut Told, sealing: &mut Result<Sealing, SealFolderError>, piece: &Piece) {
    if let Piece::Line(line) = piece {
        told.line(line);
    }
    write(sealing, |sealing| sealing.piece(piece));
}

impl Following {
    /// Of `unsealed`, none of whose logs is read.
    pub fn begin(unsealed: Unsealed) -> Self {
        Self {
            sealing: unsealed.begin().inspect_err(unwritten),
            unsealed,
            logs: BTreeMap::new(),
        }
    }

    /// Whether its database could be written so far. One that could not is deleted, and
    /// the end's account says why.
    pub const fn writes(&self) -> bool {
        self.sealing.is_ok()
    }

    /// Reads on what each log's file holds by now, until all is read, the database
    /// cannot be written or `ended`. What it cannot read or list is left for the end to
    /// judge.
    pub fn look(&mut self, ended: impl Fn() -> bool) {
        let folder = self.unsealed.path().join(LOGS);
        for id in logs_in(&folder).unwrap_or_default() {
            let fresh = || (LogReader::new(id), Told::default());
            let (log, told) = self.logs.entry(id).or_insert_with(fresh);
            while self.sealing.is_ok()
                && !ended()
                && log.look(on_disk(&folder), PIECE, |next| {
                    piece(told, &mut self.sealing, &next);
                })
            {}
        }
    }

    /// Its database fails, as at a full disk.
    #[cfg(test)]
    fn fail(&mut self) {
        let full = std::io::Error::from(std::io::ErrorKind::StorageFull);
        let path = self.unsealed.path().to_owned();
        self.sealing = Err(SealFolderError::Io { path, error: full });
    }

    /// Finalizes the folder's logs, those read so far from where they were left.
    pub fn finish(self, guardian: &GuardianExit<'_>, running: Running) -> Ready {
        let Self {
            unsealed,
            sealing,
            logs,
        } = self;
        let finalized = finalize_logs(&unsealed, (sealing, logs), guardian, running);
        Ready::Unsealed(unsealed, finalized)
    }
}

/// The folder `logs`, read by this process, which has no recorder.
fn on_disk(logs: &Path) -> LogsFolder<'_> {
    LogsFolder::new(logs, |path| std::fs::File::open(path))
}

/// The logs whose frames files the folder `logs` holds ([`frames_logs`]).
fn logs_in(logs: &Path) -> Result<Vec<LogId>, LoadError> {
    let entries = std::fs::read_dir(logs).and_then(|entries| {
        let paths = entries.map(|entry| Ok(entry?.path()));
        paths.collect::<std::io::Result<Vec<_>>>()
    });
    frames_logs(entries.map_err(|error| LoadError::Io {
        path: logs.to_owned(),
        error,
    })?)
}

/// Finalizes every log of `folder` but those whose process still runs, which are
/// treated as `running` says. Refusing, a process that may run refuses the whole
/// folder, finalizing nothing: the user who finalizes may be allowed less than
/// Verbatim is. Each log is read to its end, from where `read` left it, once every
/// process waited for has ended, since its rest is saved by its parent.
///
/// The logs are read through though the database cannot be written, since the
/// account tells of each.
fn finalize_logs(
    unsealed: &Unsealed,
    (mut sealing, mut read): (
        Result<Sealing, SealFolderError>,
        BTreeMap<LogId, (LogReader, Told)>,
    ),
    guardian: &GuardianExit<'_>,
    running: Running,
) -> Result<Finalized, String> {
    let folder = unsealed.path().join(LOGS);
    let listed = logs_in(&folder)
        .map_err(|error| format!("the folder's logs could not be listed: {error}"))?;
    let mut outcomes: BTreeMap<LogId, Outcome> = BTreeMap::new();
    let mut states: Vec<(LogId, (NonZeroU32, u64), ProcessState)> = Vec::new();
    for id in listed {
        match process_of(on_disk(&folder), id) {
            Ok(Some(process)) => states.push((id, process, probe(process.0, process.1))),
            Ok(None) => drop(outcomes.insert(id, Outcome::NotRecorded)),
            Err(why) => drop(outcomes.insert(id, Outcome::Refused(why.to_string()))),
        }
    }
    match running {
        Running::WaitUntil(deadline) => {
            for (_, _, state) in &mut states {
                if let ProcessState::Running(process) = state {
                    let left = deadline.saturating_duration_since(Instant::now());
                    if let Ok(true) = process.wait_exit(left) {
                        *state = ProcessState::Ended;
                    }
                }
            }
        }
        Running::Refuse => {
            let busy: Vec<String> = states
                .iter()
                .filter_map(|(id, _, state)| match state {
                    ProcessState::Ended => None,
                    ProcessState::Running(_) => Some(format!("{id} still runs")),
                    ProcessState::Unknown(why) => Some(format!("{id}: {why}")),
                })
                .collect();
            if !busy.is_empty() {
                return Err(format!(
                    "the folder is still being written: {}",
                    busy.join("; ")
                ));
            }
        }
        Running::Stopped => {}
    }
    let stopped = matches!(running, Running::Stopped);
    let mut told = Told::default();
    let mut logs = Vec::new();
    let mut ran_on = BTreeSet::new();
    for (id, process, state) in states {
        if let ProcessState::Running(_) = state
            && !stopped
        {
            let why = "its process still ran at the deadline".to_owned();
            outcomes.insert(id, Outcome::Left(why));
            continue;
        }
        let fresh = || (LogReader::new(id), Told::default());
        let (log, mut tells) = read.remove(&id).unwrap_or_else(fresh);
        let log = log.finish(on_disk(&folder), |next| {
            piece(&mut tells, &mut sealing, &next);
        });
        told.join(tells);
        let left = match log {
            Ok((FramesLog::Loaded { log, short }, end)) => {
                if end == Some(Rest::Stopped) {
                    ran_on.insert(id);
                }
                write(&mut sealing, |sealing| {
                    sealing.log(id, &log.header, log.lacks)
                });
                logs.push((id, process, log, short));
                continue;
            }
            Ok((FramesLog::Empty, _)) => Outcome::Empty,
            Ok((FramesLog::Lost(why), _)) => Outcome::Lost(why),
            Ok((FramesLog::NotRecorded, _)) => Outcome::NotRecorded,
            Err(why) => Outcome::Refused(why.to_string()),
        };
        outcomes.insert(id, left);
    }
    let now = verbatim_process::clock::now_us();
    // A recording ends with the Core whose stop was saved, though the guardian's
    // log may go on to the next one's start.
    let last = ran_on.iter().filter_map(|id| id.generation()).min();
    let later = |id: &LogId| {
        (last.zip(id.generation())).is_some_and(|(last, generation)| generation > last)
    };
    for id in told.started() {
        if !later(&id) {
            outcomes.entry(id).or_insert(Outcome::NotRecorded);
        }
    }
    for (id, process, log, short) in logs {
        let exit = if ran_on.contains(&id) {
            Exit::RanOn
        } else {
            exit_of(id, process, told.exit_codes(), guardian)
        };
        let end = (id, log.last, log.stopped.as_ref());
        let (lines, exit, short) = last_lines(end, short, exit, now);
        for line in &lines {
            write(&mut sealing, |sealing| sealing.line(line));
        }
        let outcome = Outcome::Finalized {
            short,
            before: log.lacks.map(|lacks| lacks.count),
            // No replay runs the guardian.
            startless: id != LogId::Guardian && log.startless,
            exit: format!("{exit:?}"),
        };
        outcomes.insert(id, outcome);
    }
    let left = |outcome: &Outcome| matches!(outcome, Outcome::Left(_) | Outcome::Refused(_));
    Ok(Finalized {
        sealing: sealing.map(Box::new),
        all: !outcomes.values().any(left),
        logs: outcomes
            .into_iter()
            .map(|(id, outcome)| LogOutcome {
                log: id.to_string(),
                outcome,
            })
            .collect(),
    })
}

/// Writes into `sealing` with `write`, unless an earlier write failed.
fn write(
    sealing: &mut Result<Sealing, SealFolderError>,
    write: impl FnOnce(&mut Sealing) -> Result<(), SealFolderError>,
) {
    if let Ok(open) = sealing
        && let Err(why) = write(open)
    {
        unwritten(&why);
        *sealing = Err(why);
    }
}

/// Logs that the database could not be written, for `why`.
fn unwritten(why: &SealFolderError) {
    log::warning!(Category::Recording, %why, "the recording's database could not be written; its logs are kept");
}

/// Finishes `folder`: joins the video of one not sealed with `join`, given the
/// Cores whose logs are its, then
/// seals it if every log is finalized, the one order that has the database
/// list the video; deletes the files the database holds; and writes the
/// account of `by` into `token`, renamed `recorder.jsonl`. A folder that is
/// not sealed keeps every file, and the account and the error say why.
///
/// # Errors
///
/// The folder was not sealed, which the account says, or the account could
/// not be written.
pub fn finish(
    folder: Ready,
    token: Token,
    by: By,
    join: impl FnOnce(&Unsealed, BTreeSet<LogId>) -> Join,
) -> Result<(), String> {
    let (path, video, logs) = match folder {
        Ready::Sealed(sealed) => {
            let path = sealed.path().to_owned();
            let video = crate::join::joined_before(&sealed);
            report_unjoined(&path, &video);
            (path, video, Logs::SealedBefore(delete_sealed(&sealed)))
        }
        Ready::Unsealed(unsealed, finalized) => {
            let path = unsealed.path().to_owned();
            let logs = finalized.iter().flat_map(|finalized| &finalized.logs);
            let cores = logs.filter_map(|log| match log.log.parse().ok()? {
                core @ LogId::Core { .. } => Some(core),
                LogId::Guardian | LogId::Reader { .. } => None,
            });
            let video = join(&unsealed, cores.collect());
            report_unjoined(&path, &video);
            let logs = match finalized {
                Err(why) => Logs::Failed(why),
                Ok(Finalized {
                    logs, all: false, ..
                }) => {
                    let left = |log: &&LogOutcome| {
                        matches!(log.outcome, Outcome::Left(_) | Outcome::Refused(_))
                    };
                    let left = logs.iter().filter(left);
                    let left =
                        left.filter_map(|log| Some(format!("{}: {}", log.log, log.fault()?)));
                    let left = left.collect::<Vec<_>>().join("; ");
                    Logs::Finished {
                        logs,
                        seal: Seal::Failed(left),
                    }
                }
                Ok(Finalized {
                    logs,
                    all: true,
                    sealing,
                }) => Logs::Finished {
                    logs,
                    seal: match sealing.and_then(|sealing| unsealed.seal(*sealing)) {
                        Ok(sealed) => Seal::Sealed(delete_sealed(&sealed)),
                        Err(error) => Seal::Failed(error.to_string()),
                    },
                },
            };
            (path, video, logs)
        }
    };
    let account = Account { by, logs, video };
    let sealed = account.unsealed(&path).map_or(Ok(()), Err);
    let written = write_account(token, &account, &path.join(ACCOUNT));
    match (sealed, written) {
        (Err(unsealed), Err(unwritten)) => Err(format!("{unsealed}. {unwritten}")),
        (sealed, written) => sealed.and(written),
    }
}

/// Deletes the files the database of `folder` holds, logging those that
/// could not be.
fn delete_sealed(folder: &SealedFolder) -> Sealed {
    let database = folder.database().display().to_string();
    let files: Vec<LeftOver> = folder
        .delete_sealed()
        .into_iter()
        .map(|(path, error)| LeftOver {
            file: path.display().to_string(),
            why: error.to_string(),
        })
        .collect();
    if files.is_empty() {
        return Sealed::Clean(database);
    }
    log::warning!(
        Category::Recording,
        ?files,
        database,
        "the recording was sealed, with files left over that could not be deleted; the database holds what is in them, so they can be deleted"
    );
    Sealed::FilesLeftOver { database, files }
}

/// Logs a join of the video in `folder` that failed, naming the video's
/// files, which are kept.
fn report_unjoined(folder: &Path, video: &Join) {
    match video {
        Join::Failed { why, .. } => {
            let kept = match video_files(folder) {
                Ok(kept) => kept.join(", "),
                Err(error) => format!("the folder could not be read: {error}"),
            };
            log::error!(
                Category::Recording,
                why, kept, folder = %folder.display(), "the recording's video was not joined with its sound; its files are kept as they are"
            );
        }
        Join::Joined { .. } | Join::NoVideo(_) | Join::JoinedBefore | Join::NotAtThisLevel => {}
    }
}

/// The names of the video's files in `folder`: every extra file that is no
/// crash's dump.
fn video_files(folder: &Path) -> std::io::Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in std::fs::read_dir(folder)? {
        let name = entry?.file_name();
        let Some(name) = name.to_str() else { continue };
        if Extra::parse(name).is_some_and(|extra| extra.dump().is_none()) {
            names.push(name.to_owned());
        }
    }
    names.sort();
    Ok(names)
}

/// A log's exit code: the guardian's from its handle, any other's from the
/// guardian's log or Core's ([`Told::exit_codes`]).
fn exit_of(
    id: LogId,
    process: (NonZeroU32, u64),
    codes: &BTreeMap<(NonZeroU32, u64), u32>,
    guardian: &GuardianExit<'_>,
) -> Exit {
    match (id, guardian) {
        (LogId::Guardian, GuardianExit::Held(handle)) => match handle.exit() {
            ExitRead::Exited(code) => Exit::Code(code),
            ExitRead::Running | ExitRead::Unread(_) | ExitRead::WaitFailed(_) => Exit::Unknown,
        },
        (LogId::Guardian, GuardianExit::NotHeld)
        | (LogId::Core { .. } | LogId::Reader { .. }, _) => codes
            .get(&process)
            .map_or(Exit::Unknown, |&code| Exit::Code(code)),
    }
}

/// `--finalize <folder>`: takes the folder's token, refuses a folder that is
/// done, or that running processes still write, which they do not once the
/// recording was stopped, and finishes it without waiting. A folder that could not
/// be sealed is an error; one sealed with files left over is not, since its
/// recording is whole.
pub fn finalize_command(folder: &Path) -> Result<(), String> {
    let done = folder.join(ACCOUNT);
    let finished = || {
        Err(format!(
            "{} is finished already; if its recorder.jsonl says it was not sealed or names files left over, delete that file once the cause is gone and run this again",
            folder.display()
        ))
    };
    // Checked before the token is made, so that a finished folder gains no
    // file, and again once it is held, against a recording process that
    // finished in between.
    if done.exists() {
        return finished();
    }
    let token = Token::take(&folder.join("recorder.jsonl.part"), false)
        .map_err(|error| format!("{}: {error}", folder.display()))?;
    if done.exists() {
        return finished();
    }
    // The guardian saves its rest last at a stop.
    let stopped = folder
        .join(LOGS)
        .join(rest_file(LogId::Guardian, Rest::Stopped));
    let running = match stopped.try_exists() {
        Ok(true) => Running::Stopped,
        Ok(false) => Running::Refuse,
        Err(error) => return Err(format!("{}: {error}", folder.display())),
    };
    match finalize_folder(folder, &GuardianExit::NotHeld, running)? {
        // Nothing was finalized, so there is nothing to account for.
        Ready::Unsealed(_, Err(why)) => Err(why),
        ready @ (Ready::Sealed(_) | Ready::Unsealed(_, Ok(_))) => {
            finish(ready, token, By::FinalizeCommand, crate::join::join)
        }
    }
}

/// Writes `account` into the token and renames it `recorder.jsonl`.
fn write_account(token: Token, account: &Account, done: &Path) -> Result<(), String> {
    let mut text = serde_json::to_string(account)
        .map_err(|error| format!("the account could not be written as JSON: {error}"))?;
    text.push('\n');
    token
        .finish(text.as_bytes(), done)
        .map_err(|error| format!("{} could not be written: {error}", done.display()))
}

/// The time left of `bound` since `from`.
pub fn left(from: Instant, bound: Duration) -> Instant {
    from.checked_add(bound).unwrap_or(from)
}

#[cfg(test)]
mod tests;
