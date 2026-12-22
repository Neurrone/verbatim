//! Finishing a folder. One sealed already has the files its database holds
//! deleted, and no log of it is read. In any other, each log's process is
//! parsed as ended, running or unknown; the running waited for until one
//! deadline; each ended log read and finalized with its exit code; and the folder
//! sealed once every log is and the video is joined, since the seal lists
//! the video. The account is written into the token and renamed
//! `recorder.jsonl`.

use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU32;
use std::path::Path;
use std::time::{Duration, Instant};

use verbatim_log::{self as log, Category};
use verbatim_process::ExitRead;
use verbatim_process::guardian::job::{Access, ProcessHandle};
use verbatim_recording::account::{
    ACCOUNT, Account, By, Join, LeftOver, LogOutcome, Logs, Outcome, Seal, Sealed,
};
use verbatim_recording::copying::{LOGS, Rest, stop_saved};
use verbatim_recording::extra::Extra;
use verbatim_recording::finalize::{Recorded, exit_codes, finalize, started};
use verbatim_recording::ids::LogId;
use verbatim_recording::line::Exit;
use verbatim_recording::load::{
    Folder, FramesLog, frames_logs, load_recorded, process_of, startless,
};
use verbatim_recording_db::{FolderState, SealedFolder, Unsealed};
use verbatim_win32::token::Token;

/// `ERROR_INVALID_PARAMETER`, which `OpenProcess` gives for an id no
/// process has.
const INVALID_PARAMETER: i32 = 87;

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

/// Parses the state of the process `pid`, created at `created`.
fn probe(pid: NonZeroU32, created: u64) -> ProcessState {
    match ProcessHandle::open(pid.get(), Access::Watch) {
        Ok(process) => match process.created() {
            Err(error) => ProcessState::Unknown(format!("its creation time is unread: {error}")),
            // The id was reused by another process.
            Ok(made) if made != created => ProcessState::Ended,
            Ok(_) => match process.exit() {
                ExitRead::Running => ProcessState::Running(process),
                ExitRead::Exited(_) | ExitRead::Unread(_) => ProcessState::Ended,
                ExitRead::WaitFailed(error) => {
                    ProcessState::Unknown(format!("whether it has exited is unread: {error}"))
                }
            },
        },
        Err(error) if error.raw_os_error() == Some(INVALID_PARAMETER) => ProcessState::Ended,
        Err(error) => ProcessState::Unknown(error.to_string()),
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
    /// The logs finalized.
    folder: Folder,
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
            let finalized = finalize_logs(&unsealed, guardian, running);
            Ok(Ready::Unsealed(unsealed, finalized))
        }
        Err(error) => Err(format!(
            "whether {} is sealed could not be read: {error}. It keeps every file. Once it can be read, run verbatim-recorder --finalize on it",
            folder.display()
        )),
    }
}

/// Finalizes every log of `folder` but those whose process still runs, which are
/// treated as `running` says. Refusing, a process that may run refuses the whole
/// folder, finalizing nothing: the user who finalizes may be allowed less than
/// Verbatim is. Each log is read once every process waited for has ended, since
/// its rest is saved by its parent.
fn finalize_logs(
    folder: &Unsealed,
    guardian: &GuardianExit<'_>,
    running: Running,
) -> Result<Finalized, String> {
    let folder = folder.path().join(LOGS);
    let listed = frames_logs(&folder)
        .map_err(|error| format!("the folder's logs could not be listed: {error}"))?;
    let mut outcomes: BTreeMap<LogId, Outcome> = BTreeMap::new();
    let mut states: Vec<(LogId, (NonZeroU32, u64), ProcessState)> = Vec::new();
    for id in listed {
        match process_of(&folder, id) {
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
    let mut processes = BTreeMap::new();
    let mut logs: Vec<Recorded> = Vec::new();
    let mut ran_on = BTreeSet::new();
    for (id, process, state) in states {
        if let ProcessState::Running(_) = state
            && !stopped
        {
            let why = "its process still ran at the deadline".to_owned();
            outcomes.insert(id, Outcome::Left(why));
            continue;
        }
        let left = match load_recorded(&folder, id) {
            Ok((FramesLog::Loaded { log, short }, end)) => {
                if end == Some(Rest::Stopped) {
                    ran_on.insert(id);
                }
                processes.insert(id, process);
                logs.push(Recorded { log: *log, short });
                continue;
            }
            Ok((FramesLog::Empty, _)) => Outcome::Empty,
            Ok((FramesLog::NotRecorded, _)) => Outcome::NotRecorded,
            Err(why) => Outcome::Refused(why.to_string()),
        };
        outcomes.insert(id, left);
    }
    let codes = exit_codes(logs.iter().map(|recorded| &recorded.log));
    let now = verbatim_process::clock::now_us();
    // A recording ends with the Core whose stop was saved, though the guardian's
    // log may go on to the next one's start.
    let last = ran_on.iter().filter_map(|id| id.generation()).min();
    let later = |id: &LogId| {
        (last.zip(id.generation())).is_some_and(|(last, generation)| generation > last)
    };
    for id in started(logs.iter().map(|recorded| &recorded.log)) {
        if !later(&id) {
            outcomes.entry(id).or_insert(Outcome::NotRecorded);
        }
    }
    let logs = logs.into_iter().map(|recorded| {
        let id = recorded.log.id;
        let exit = if ran_on.contains(&id) {
            Exit::RanOn
        } else {
            exit_of(id, processes.get(&id), &codes, guardian)
        };
        let Recorded { log, short } = finalize(recorded, exit, now);
        let outcome = Outcome::Finalized {
            short,
            before: log.lacks.map(|lacks| lacks.count),
            // No replay runs the guardian.
            startless: id != LogId::Guardian && startless(&log),
            exit: format!("{exit:?}"),
        };
        outcomes.insert(id, outcome);
        log
    });
    let folder = Folder {
        logs: logs.collect(),
    };
    let left = |outcome: &Outcome| matches!(outcome, Outcome::Left(_) | Outcome::Refused(_));
    Ok(Finalized {
        folder,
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
                    folder,
                }) => Logs::Finished {
                    logs,
                    seal: match unsealed.seal(&folder) {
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
/// guardian's log or Core's ([`exit_codes`]).
fn exit_of(
    id: LogId,
    process: Option<&(NonZeroU32, u64)>,
    codes: &BTreeMap<(NonZeroU32, u64), u32>,
    guardian: &GuardianExit<'_>,
) -> Exit {
    match (id, guardian) {
        (LogId::Guardian, GuardianExit::Held(handle)) => match handle.exit() {
            ExitRead::Exited(code) => Exit::Code(code),
            ExitRead::Running | ExitRead::Unread(_) | ExitRead::WaitFailed(_) => Exit::Unknown,
        },
        (LogId::Guardian, GuardianExit::NotHeld)
        | (LogId::Core { .. } | LogId::Reader { .. }, _) => process
            .and_then(|key| codes.get(key))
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
    let running = match stop_saved(&folder.join(LOGS), LogId::Guardian) {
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
mod tests {
    use std::num::{NonZeroU32, NonZeroU64};
    use std::os::windows::fs::OpenOptionsExt as _;
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::sync::atomic::AtomicU64;

    use verbatim_log::LineKind;
    use verbatim_process::guardian::job::{Access, ProcessHandle};
    use verbatim_process::recording::args::RecordingLevel;
    use verbatim_process::recording::link::{RecorderLink, RecorderStart};
    use verbatim_recording::copying::{Copying, LOGS, Rest, copy, frames_file, save_rest};
    use verbatim_recording::ids::LogId;
    use verbatim_recording::line::{
        Apartment, Exit, Header, Kind, ProcessStart, Profile, ThreadRole, ThreadStart, VERSION,
        VideoStart, Windows,
    };
    use verbatim_recording::load::Ending;
    use verbatim_recording::recorder::Recorder;
    use verbatim_recording::recorder::route::Route;
    use verbatim_recording::recorder::testing::TestLines as _;
    use verbatim_recording::ring::{RingReader, SLOT_BYTES, ring};
    use verbatim_recording::utf16::Utf16;
    use verbatim_test_log::logged;
    use verbatim_test_temp::TempFolder;
    use verbatim_win32::token::Token;

    use super::{GuardianExit, Ready, Running};

    /// The logs' folder of `folder`, made at the first ask.
    fn logs(folder: &TempFolder) -> PathBuf {
        let logs = folder.path().join(LOGS);
        std::fs::create_dir_all(&logs).unwrap();
        logs
    }

    /// The log of a Core of `generation` in `folder`, whose `process` line
    /// names this test's own process, with `created` as its creation time,
    /// copied by the product's copier and its rest saved where `rest`. It says
    /// that it launched outpost 9, which has no log.
    fn copied(folder: &TempFolder, generation: u32, created: u64, rest: bool) -> LogId {
        let rest = rest.then_some(Rest::Ended);
        copied_after(folder, core(generation), created, rest, (0, true))
    }

    /// The log of a Core of `generation`, this test's own process.
    fn core(generation: u32) -> LogId {
        LogId::Core {
            pid: NonZeroU32::new(std::process::id()).unwrap(),
            generation: NonZeroU32::new(generation).unwrap(),
        }
    }

    /// The log `id`, as [`copied`] has it, its copying begun after `before` lines,
    /// with none written after it unless it `launches`, and saved to `rest`.
    fn copied_after(
        folder: &TempFolder,
        id: LogId,
        created: u64,
        rest: Option<Rest>,
        (before, launches): (u64, bool),
    ) -> LogId {
        let pid = match id {
            LogId::Core { pid, .. } => pid,
            LogId::Guardian | LogId::Reader { .. } => NonZeroU32::new(std::process::id()).unwrap(),
        };
        let header = Header {
            version: VERSION,
            commit: "x".to_owned(),
            profile: Profile::Debug,
            windows: Windows {
                build: 1,
                revision: 1,
                display_version: Utf16::from("25H2"),
                uia_core: Utf16::from("1"),
            },
            frequency: NonZeroU64::MIN,
            offset: 0,
            video: VideoStart::None,
        };
        let words: Arc<[AtomicU64]> = (0..1 << 17).map(|_| AtomicU64::new(0)).collect();
        let (sink, store) = ring(Arc::clone(&words), SLOT_BYTES).unwrap();
        let recorder = Recorder::start(
            Box::new(sink),
            Box::new(store),
            id,
            &header,
            ProcessStart {
                pid,
                image: Utf16::from("core.exe"),
                created,
                start: verbatim_recording::start::Start::Unreplayed,
            },
            ThreadStart {
                name: Some("main".to_owned()),
                role: ThreadRole::Named("main".to_owned()),
                apartment: Apartment::None,
            },
            Box::new(|| 1),
        )
        .unwrap();
        let reader = || RingReader::of(Arc::clone(&words)).unwrap();
        for us in 0..before {
            recorder.clock(us);
        }
        let copying = Arc::new(Copying::from_newest(reader()));
        let mut held = Some(Arc::clone(&copying));
        if launches {
            recorder.send(
                Route::CoreInbox,
                serde_json::json!({"Launched": [5, {"pid": 9, "kind": "Outpost"}]}),
            );
        }
        let make = || std::fs::File::create_new(logs(folder).join(frames_file(id)));
        assert_eq!(copy(copying, make, || drop(held.take())), None);
        if let Some(rest) = rest {
            save_rest(&reader(), &logs(folder), id, rest).unwrap();
        }
        id
    }

    /// A Core's whole log, as [`copied`] leaves it.
    fn log_of_this_process(folder: &TempFolder, created: u64) {
        copied(folder, 1, created, true);
    }

    /// This process's creation time.
    fn created() -> u64 {
        ProcessHandle::open(std::process::id(), Access::Watch)
            .unwrap()
            .created()
            .unwrap()
    }

    /// `--finalize` refuses a folder whose process still runs, leaving it
    /// unfinished.
    #[test]
    fn the_finalize_command_refuses_a_live_folder() {
        let folder = TempFolder::new("finalize-live");
        log_of_this_process(&folder, created());
        let refused = super::finalize_command(folder.path());
        assert!(refused.is_err(), "{refused:?}");
        assert!(!folder.path().join("recorder.jsonl").exists());
    }

    /// A log whose process id is now another process's, made later, is
    /// taken as ended and finalized.
    #[test]
    fn a_reused_process_id_is_taken_as_ended() {
        let folder = TempFolder::new("finalize-reused");
        log_of_this_process(&folder, created().saturating_sub(1));
        assert_eq!(super::finalize_command(folder.path()), Ok(()));
        assert!(folder.path().join("recorder.jsonl").exists());
    }

    /// The names in `folder`, less the database and the account.
    fn extra(folder: &TempFolder) -> Vec<String> {
        let mut names: Vec<String> = std::fs::read_dir(folder.path())
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .filter(|name| !["recording.sqlite", "recorder.jsonl"].contains(&name.as_str()))
            .collect();
        names.sort();
        names
    }

    /// The names the database of `folder` lists, none of them missing or
    /// changed and none unlisted.
    fn listed(folder: &TempFolder) -> Vec<String> {
        let database = folder.path().join(verbatim_recording_db::DATABASE);
        let files = verbatim_recording_db::files(&database).unwrap();
        assert_eq!(files.wrong(), Vec::<String>::new());
        files
            .listed
            .into_iter()
            .map(|(file, _)| file.name)
            .collect()
    }

    /// A folder whose recording process died before the seal, a crash's
    /// dump and an unfinished one in it, is finished by `--finalize`, which
    /// lists all it leaves beside the database: here the capture and the
    /// join's own log too, which the failed join makes, so the seal came
    /// after the join. Its account names the sound file its Core never made.
    #[test]
    fn a_folder_finished_later_lists_every_file_left_in_it() {
        use verbatim_recording::video::{VideoLine, line_text};
        let folder = TempFolder::new("finalize-extra");
        log_of_this_process(&folder, created().saturating_sub(1));
        let start = VideoLine::VideoStart {
            at: 5,
            rate: 15,
            width: 8,
            height: 6,
        };
        for (name, text) in [
            ("recorder.jsonl.part", ""),
            ("crash-core-7-1-crash.dmp", "a dump"),
            ("crash-core-8-2-hang.dmp.part", ""),
            ("video-capture.mp4", "no video"),
            ("video.jsonl", line_text(&start).unwrap().as_str()),
        ] {
            std::fs::write(folder.path().join(name), text).unwrap();
        }
        let (finished, lines) = logged(|| super::finalize_command(folder.path()));
        assert_eq!(finished, Ok(()));
        let unjoined = lines
            .iter()
            .find(|line| line.message.contains("video was not joined"))
            .expect("the failed join is logged");
        assert_eq!(unjoined.kind, LineKind::Error);
        let kept = unjoined.fields.iter().find(|(name, _)| *name == "kept");
        let kept = &kept.expect("the files kept").1;
        assert!(kept.contains("video-capture.mp4, video-join.log"), "{kept}");
        let left = [
            "crash-core-7-1-crash.dmp",
            "crash-core-8-2-hang.dmp.part",
            "video-capture.mp4",
            "video-join.log",
        ];
        assert_eq!(extra(&folder), left);
        assert_eq!(listed(&folder), left);
        let silent = format!(r#""entry":"speech-{}.wav""#, core(1));
        let sounds = account(&folder);
        assert_eq!(sounds.matches(&silent).count(), 1, "{sounds}");

        // Its recording process died after the seal and before the account:
        // finished again, it is as its database lists it.
        std::fs::remove_file(folder.path().join("recorder.jsonl")).unwrap();
        assert_eq!(super::finalize_command(folder.path()), Ok(()));
        assert_eq!(listed(&folder), left);
        let account = std::fs::read_to_string(folder.path().join("recorder.jsonl")).unwrap();
        assert!(
            account.contains("sealed with its video unjoined"),
            "{account}"
        );
    }

    /// A folder that cannot be sealed once its video is joined keeps every
    /// file, is an error, and its account says why; once the cause is gone and the
    /// account deleted, `--finalize` seals it, with its video listed.
    #[test]
    fn a_seal_that_fails_after_the_join_loses_nothing() {
        let folder = TempFolder::new("finalize-unsealed");
        log_of_this_process(&folder, created().saturating_sub(1));
        let finish = |unsealable: bool| {
            let token = Token::take(&folder.path().join("recorder.jsonl.part"), false).unwrap();
            let ready = super::finalize_folder(
                folder.path(),
                &super::GuardianExit::NotHeld,
                super::Running::Refuse,
            );
            super::finish(
                ready.unwrap(),
                token,
                super::By::FinalizeCommand,
                |folder, _| {
                    let folder = folder.path();
                    std::fs::write(folder.join("video.mp4"), "joined").unwrap();
                    if unsealable {
                        std::fs::write(folder.join("markers.jsonl"), "cut").unwrap();
                    }
                    super::Join::Joined {
                        joined: 1,
                        skipped: Vec::new(),
                    }
                },
            )
        };
        let before = extra(&folder);
        let failed = finish(true);
        assert!(
            failed
                .as_ref()
                .is_err_and(|why| why.contains("markers.jsonl, line 1: ")),
            "{failed:?}"
        );
        let account = std::fs::read_to_string(folder.path().join("recorder.jsonl")).unwrap();
        assert!(account.contains("markers.jsonl, line 1: "), "{account}");
        let kept = extra(&folder);
        for name in before.iter().map(String::as_str).chain(["video.mp4"]) {
            assert!(kept.iter().any(|left| left == name), "{name}: {kept:?}");
        }

        std::fs::remove_file(folder.path().join("markers.jsonl")).unwrap();
        std::fs::remove_file(folder.path().join("recorder.jsonl")).unwrap();
        assert_eq!(super::finalize_command(folder.path()), Ok(()));
        assert_eq!(listed(&folder), ["video.mp4"]);
    }

    /// The account of `folder`, as text.
    fn account(folder: &TempFolder) -> String {
        std::fs::read_to_string(folder.path().join("recorder.jsonl")).unwrap()
    }

    /// `path` held open by another program that lets nobody delete it.
    fn held(path: &Path) -> std::fs::File {
        const SHARE_READ_WRITE: u32 = 3;
        std::fs::File::options()
            .read(true)
            .share_mode(SHARE_READ_WRITE)
            .open(path)
            .unwrap()
    }

    /// The logs another program holds as the folder is sealed stay, named as
    /// left over and not as unlisted, and the folder is sealed; so it is
    /// however often `--finalize` runs, as after a recording process gone as it
    /// deleted them, until they can be deleted.
    #[test]
    fn logs_held_open_are_left_over_in_a_sealed_folder() {
        let folder = TempFolder::new("finalize-held");
        let id = copied(&folder, 1, created().saturating_sub(1), true);
        let kept = held(&logs(&folder).join(frames_file(id)));
        for _ in 0..2 {
            assert_eq!(super::finalize_command(folder.path()), Ok(()));
            let account = account(&folder);
            assert!(!account.contains("failed"), "{account}");
            assert!(account.contains("logs\",\"why\""), "{account}");
            assert_eq!(extra(&folder), ["logs"]);
            assert_eq!(listed(&folder), Vec::<String>::new());
            std::fs::remove_file(folder.path().join("recorder.jsonl")).unwrap();
        }
        drop(kept);
        assert_eq!(super::finalize_command(folder.path()), Ok(()));
        assert!(!account(&folder).contains("why"));
        assert_eq!(extra(&folder), Vec::<String>::new());
    }

    /// A log whose rest nobody saved is sealed with a `cut` that says why,
    /// one ended before its start was written is named as not recorded and
    /// fails nothing, and one that is another's file fails the seal.
    #[test]
    fn a_short_log_is_sealed_as_cut_and_one_not_begun_as_not_recorded() {
        let folder = TempFolder::new("finalize-short");
        let before = created().saturating_sub(1);
        copied(&folder, 1, before, true);
        copied(&folder, 2, before, false);
        std::fs::write(logs(&folder).join("core-9-3.frames"), b"").unwrap();
        let another = logs(&folder).join("core-9-4.frames");
        std::fs::write(&another, [7; 64]).unwrap();
        let refused = super::finalize_command(folder.path());
        assert!(refused.is_err(), "{refused:?}");
        assert!(account(&folder).contains("is not its file's mark"));
        std::fs::remove_file(another).unwrap();
        std::fs::remove_file(folder.path().join("recorder.jsonl")).unwrap();

        assert_eq!(super::finalize_command(folder.path()), Ok(()));
        let account = account(&folder);
        // One whose file was never made is named by the process that knows it.
        for missing in ["guardian", "core-9-3", "outpost-9-1-5", "outpost-9-2-5"] {
            let line = format!("\"{missing}\",\"outcome\":\"not_recorded\"");
            assert!(account.contains(&line), "{missing}: {account}");
        }
        let database = folder.path().join(verbatim_recording_db::DATABASE);
        let sealed = verbatim_recording_db::load(&database).unwrap();
        let cuts = sealed.logs.iter().map(|log| {
            log.lines.iter().any(|line| {
                matches!(&line.line.kind, Kind::Cut(cut)
                    if cut.why.contains("nothing holds what its ring had after"))
            })
        });
        assert_eq!(cuts.collect::<Vec<_>>(), [false, true], "{account}");
    }

    /// A process recorded in mid-run is sealed with how many lines it wrote
    /// before, which the account gives too; one that wrote nothing after is empty,
    /// and fails nothing.
    #[test]
    fn a_log_begun_in_mid_run_says_what_it_lacks_and_an_empty_one_fails_nothing() {
        let folder = TempFolder::new("finalize-mid-run");
        let before = created().saturating_sub(1);
        let ended = Some(Rest::Ended);
        copied_after(&folder, core(1), before, ended, (4, true));
        copied_after(&folder, core(2), before, ended, (4, false));
        assert_eq!(super::finalize_command(folder.path()), Ok(()));
        let account = account(&folder);
        assert!(
            account.contains(r#""short":null,"before":4,"startless":true,"#),
            "{account}"
        );
        assert!(account.contains(r#""outcome":"empty""#), "{account}");
        let database = folder.path().join(verbatim_recording_db::DATABASE);
        let sealed = verbatim_recording_db::load(&database).unwrap();
        let lacks = sealed
            .logs
            .iter()
            .map(|log| log.lacks.map(|lacks| (lacks.first.get(), lacks.count)));
        assert_eq!(lacks.collect::<Vec<_>>(), [Some((3, 4))]);
    }

    /// A recording that was stopped is sealed though its processes run on, each
    /// log ending at the stop where its rest was saved then, also where its
    /// process has ended since, short where none was, and with its process where
    /// that ended before. Until the guardian has saved its own rest, last of all,
    /// the folder is refused.
    #[test]
    fn a_stopped_recording_is_sealed_while_its_processes_run() {
        let folder = TempFolder::new("finalize-stopped");
        let (runs, ended) = (created(), created().saturating_sub(1));
        let (stop, all) = (Some(Rest::Stopped), (0, true));
        copied_after(&folder, core(1), runs, stop, all);
        copied_after(&folder, core(2), runs, None, all);
        copied_after(&folder, core(3), ended, Some(Rest::Ended), all);
        copied_after(&folder, core(4), ended, stop, all);
        let refused = super::finalize_command(folder.path());
        assert!(
            refused
                .as_ref()
                .is_err_and(|why| why.contains("still runs")),
            "{refused:?}"
        );

        copied_after(&folder, LogId::Guardian, runs, stop, all);
        assert_eq!(super::finalize_command(folder.path()), Ok(()));
        let wanted = [
            (LogId::Guardian, false, Exit::RanOn),
            (core(1), false, Exit::RanOn),
            (core(2), true, Exit::Unknown),
            (core(3), false, Exit::Unknown),
            (core(4), false, Exit::RanOn),
        ];
        assert_eq!(sealed_ends(&folder), wanted, "{}", account(&folder));
    }

    /// The logs sealed in `folder`: whether each was cut, and its exit.
    fn sealed_ends(folder: &TempFolder) -> Vec<(LogId, bool, Exit)> {
        let database = folder.path().join(verbatim_recording_db::DATABASE);
        let mut ends = Vec::new();
        for log in &verbatim_recording_db::load(&database).unwrap().logs {
            let cut = (log.lines.iter()).any(|line| matches!(line.line.kind, Kind::Cut(_)));
            let Ending::Finalized { exit } = log.ending else {
                panic!("{} has no end", log.id);
            };
            ends.push((log.id, cut, exit));
        }
        ends.sort_by_key(|(id, ..)| *id);
        ends
    }

    /// A stop's rests end their logs though the guardian did not live to save its
    /// own.
    #[test]
    fn a_stop_the_guardian_did_not_finish_ends_the_logs_it_saved() {
        let folder = TempFolder::new("finalize-stop-unfinished");
        let ended = created().saturating_sub(1);
        copied_after(&folder, core(1), ended, Some(Rest::Stopped), (0, true));
        copied_after(&folder, LogId::Guardian, ended, None, (0, true));
        assert_eq!(super::finalize_command(folder.path()), Ok(()));
        let wanted = [
            (LogId::Guardian, true, Exit::Unknown),
            (core(1), false, Exit::RanOn),
        ];
        assert_eq!(sealed_ends(&folder), wanted, "{}", account(&folder));
    }

    /// A log whose process's id another account's process has now, here Windows'
    /// own, is finalized at a stop and at a quit; `--finalize`, whose user may not
    /// be allowed to open a Verbatim that runs, refuses it.
    #[test]
    fn a_process_that_cannot_be_opened_leaves_no_log_unfinalized() {
        let folder = TempFolder::new("finalize-unopened");
        let system = LogId::Core {
            pid: NonZeroU32::new(4).unwrap(),
            generation: NonZeroU32::MIN,
        };
        copied_after(&folder, system, 1, Some(Rest::Ended), (0, true));
        let state = super::probe(NonZeroU32::new(4).unwrap(), 1);
        let finalized = |running| {
            let folder = super::finalize_folder(folder.path(), &GuardianExit::NotHeld, running);
            let Ok(Ready::Unsealed(_, finalized)) = folder else {
                panic!("it is not sealed");
            };
            finalized.map(|finalized| finalized.all)
        };
        for running in [
            Running::Stopped,
            Running::WaitUntil(std::time::Instant::now()),
        ] {
            assert_eq!(finalized(running), Ok(true), "{running:?}: {state:?}");
        }
        // One allowed to open it finds that it is another.
        let unknown = matches!(state, super::ProcessState::Unknown(_));
        assert_eq!(finalized(Running::Refuse).is_err(), unknown);
    }

    /// The recording process, told of a stop, seals and ends while the guardian
    /// and the recorded processes, here this test's own, run on.
    #[test]
    fn a_recording_process_told_of_a_stop_seals_while_the_guardian_runs() {
        let folder = TempFolder::new("record-stopped");
        let runs = created();
        for id in [core(1), LogId::Guardian] {
            copied_after(&folder, id, runs, Some(Rest::Stopped), (0, true));
        }
        let link = RecorderLink::new().unwrap();
        link.stop.set().unwrap();
        let start = RecorderStart {
            folder: folder.path().to_owned(),
            level: RecordingLevel::Detailed,
            guardian: ProcessHandle::own().unwrap(),
            ready: link.ready,
            video_running: link.video_running,
            stop: link.stop,
        };
        assert_eq!(crate::record::run(start), Ok(()));
        let database = folder.path().join(verbatim_recording_db::DATABASE);
        let sealed = verbatim_recording_db::load(&database).unwrap();
        let ran_on = Ending::Finalized { exit: Exit::RanOn };
        let ends: Vec<_> = sealed.logs.iter().map(|log| log.ending).collect();
        assert_eq!(ends, [ran_on; 2], "{}", account(&folder));
    }

    /// A second finalizer of a folder, as a second recording process or the
    /// finalize command beside the first, is refused while the token is
    /// held.
    #[test]
    fn a_second_finalizer_is_refused_while_the_first_holds_the_folder() {
        let folder = TempFolder::new("finalize-twice");
        let held = Token::take(&folder.path().join("recorder.jsonl.part"), true).unwrap();
        assert!(Token::take(&folder.path().join("recorder.jsonl.part"), true).is_err());
        let refused = super::finalize_command(folder.path());
        assert!(
            refused
                .as_ref()
                .is_err_and(|why| why.contains("another finalizer")),
            "{refused:?}"
        );
        drop(held);
    }
}
