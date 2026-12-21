//! Finishing a folder. One sealed already has the files its database holds
//! deleted, and no log of it is read. In any other, each log's process is
//! parsed as ended, running or unknown; the running waited for until one
//! deadline; each ended log finalized with its exit code; and the folder
//! sealed once every log is and the video is joined, since the seal lists
//! the video. The account is written into the token and renamed
//! `recorder.jsonl`.

use std::collections::BTreeMap;
use std::num::NonZeroU32;
use std::path::Path;
use std::time::{Duration, Instant};

use verbatim_log::{self as log, Category};
use verbatim_process::ExitRead;
use verbatim_process::guardian::job::{Access, ProcessHandle};
use verbatim_recording::account::{
    Account, By, Join, LeftOver, LogOutcome, Logs, Outcome, Seal, Sealed,
};
use verbatim_recording::extra::Extra;
use verbatim_recording::finalize::{exit_codes, finalize};
use verbatim_recording::ids::LogId;
use verbatim_recording::line::{Exit, Kind};
use verbatim_recording::load::{BLOBS, Log, holds_nothing, load_files, segment_files};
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
    /// The open failed otherwise: never taken as ended.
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

/// A log's process as its `process` line names it, its id and creation
/// time, or why it names none.
type Named = Result<(NonZeroU32, u64), String>;

/// What finalizing does with a log whose process still runs.
#[derive(Clone, Copy, Debug)]
pub enum Running {
    /// Waits for it until this instant.
    WaitUntil(Instant),
    /// Refuses the whole folder: the finalize command's.
    Refuse,
}

/// A log of the folder, as read on its own, so that one log that cannot
/// be read leaves the others to be finalized.
enum Read {
    /// Loaded.
    Loaded(Box<Log>),
    /// No segment held a byte: its process ended after making its first
    /// segment and before its recorder wrote the header.
    Empty,
    /// It could not be loaded, and why.
    Refused(String),
}

/// Every log of `folder`, each read on its own.
fn read_logs(folder: &Path) -> Result<Vec<(LogId, Read)>, String> {
    let logs = segment_files(folder)
        .map_err(|error| format!("the folder's segments could not be listed: {error}"))?;
    let store = folder.join(BLOBS);
    Ok(logs
        .into_iter()
        .map(|(id, files)| {
            let read = match load_files(id, &files, &store) {
                Ok(log) => Read::Loaded(Box::new(log)),
                Err(error) => match holds_nothing(&files) {
                    Ok(true) => Read::Empty,
                    Ok(false) => Read::Refused(error.to_string()),
                    Err(unread) => Read::Refused(format!("{error}; {unread}")),
                },
            };
            (id, read)
        })
        .collect())
}

/// A log's process, from its `process` line.
fn process_of(log: &Log) -> Named {
    let Some(Kind::Process(process)) = log.lines.first().map(|first| &first.line.kind) else {
        return Err("its first line is no process line".to_owned());
    };
    Ok((process.pid, process.created))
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
    /// Whether every log was finalized.
    all: bool,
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

/// Finalizes every log of `folder` whose process has ended, waiting for the
/// running ones as `running` says. Refusing, a running or unknown process
/// refuses the whole folder, finalizing nothing.
fn finalize_logs(
    folder: &Unsealed,
    guardian: &GuardianExit<'_>,
    running: Running,
) -> Result<Finalized, String> {
    let folder = folder.path();
    let read = read_logs(folder)?;
    let codes = exit_codes(read.iter().filter_map(|(_, read)| match read {
        Read::Loaded(log) => Some(&**log),
        Read::Empty | Read::Refused(_) => None,
    }));
    let mut logs = Vec::new();
    let mut all = true;
    let mut states: Vec<(LogId, Named, ProcessState)> = Vec::new();
    for (id, read) in read {
        match read {
            Read::Loaded(log) => {
                let process = process_of(&log);
                let state = match &process {
                    Ok((pid, created)) => probe(*pid, *created),
                    Err(why) => ProcessState::Unknown(why.clone()),
                };
                states.push((id, process, state));
            }
            // Finalizing deletes its segments ([`Finalized::Empty`]).
            Read::Empty => states.push((
                id,
                Err("its recorder never started".to_owned()),
                ProcessState::Ended,
            )),
            Read::Refused(why) => {
                all = false;
                logs.push(LogOutcome {
                    log: id.to_string(),
                    outcome: Outcome::Refused(why),
                });
            }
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
    }
    for (id, process, state) in states {
        let outcome = match state {
            ProcessState::Ended => {
                let exit = exit_of(id, process.as_ref().ok(), &codes, guardian);
                match finalize(folder, id, exit, verbatim_process::clock::now_us()) {
                    Ok(done) => Outcome::Finalized {
                        how: format!("{done:?}"),
                        exit: format!("{exit:?}"),
                    },
                    Err(error) => {
                        all = false;
                        Outcome::Left(error.to_string())
                    }
                }
            }
            ProcessState::Running(_) => {
                all = false;
                Outcome::Left("its process still ran at the deadline".to_owned())
            }
            ProcessState::Unknown(why) => {
                all = false;
                Outcome::Left(why)
            }
        };
        logs.push(LogOutcome {
            log: id.to_string(),
            outcome,
        });
    }
    Ok(Finalized { logs, all })
}

/// Finishes `folder`: joins the video of one not sealed with `join`, then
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
    join: impl FnOnce(&Unsealed) -> Join,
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
            let video = join(&unsealed);
            report_unjoined(&path, &video);
            let logs = match finalized {
                Err(why) => Logs::Failed(why),
                Ok(Finalized { logs, all: false }) => Logs::Finished {
                    logs,
                    seal: Seal::Failed("a log was left unfinalized".to_owned()),
                },
                Ok(Finalized { logs, all: true }) => Logs::Finished {
                    logs,
                    seal: match unsealed.seal() {
                        Ok(sealed) => Seal::Sealed(delete_sealed(&sealed)),
                        Err(error) => Seal::Failed(error.to_string()),
                    },
                },
            };
            (path, video, logs)
        }
    };
    let sealed = match &logs {
        Logs::Failed(why)
        | Logs::Finished {
            seal: Seal::Failed(why),
            ..
        } => Err(format!(
            "the recording was not sealed: {why}. {} keeps every file. Once the cause is gone, delete its recorder.jsonl and run verbatim-recorder --finalize on the folder",
            path.display()
        )),
        Logs::SealedBefore(_)
        | Logs::Finished {
            seal: Seal::Sealed(_),
            ..
        } => Ok(()),
    };
    let written = write_account(
        token,
        &Account { by, logs, video },
        &path.join("recorder.jsonl"),
    );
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

/// `--finalize <folder>`: takes the folder's token, refuses a folder that
/// is done or still written, and finishes it without waiting. A folder that
/// could not be sealed is an error; one sealed with files left over is not,
/// since its recording is whole.
pub fn finalize_command(folder: &Path) -> Result<(), String> {
    let done = folder.join("recorder.jsonl");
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
    match finalize_folder(folder, &GuardianExit::NotHeld, Running::Refuse)? {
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
    use std::io::Read as _;
    use std::num::{NonZeroU32, NonZeroU64};
    use std::os::windows::fs::OpenOptionsExt as _;
    use std::path::{Path, PathBuf};

    use verbatim_log::LineKind;
    use verbatim_process::guardian::job::{Access, ProcessHandle};
    use verbatim_process::recording::segments::{SegmentNames, Segments};
    use verbatim_recording::ids::LogId;
    use verbatim_recording::line::{
        Apartment, Header, ProcessStart, Profile, ThreadRole, ThreadStart, VERSION, VideoStart,
        Windows,
    };
    use verbatim_recording::recorder::Recorder;
    use verbatim_recording::recorder::testing::TestLines as _;
    use verbatim_recording::utf16::Utf16;
    use verbatim_test_log::logged;
    use verbatim_test_temp::TempFolder;
    use verbatim_win32::segment::SEGMENT_BYTES;
    use verbatim_win32::token::Token;

    /// A Core log in `folder` whose `process` line names this test's own
    /// process, with `created` as its creation time, written and left.
    fn log_of_this_process(folder: &TempFolder, created: u64) {
        drop(recorder_of_this_process(folder, created));
    }

    /// The recorder of such a log, still writing.
    fn recorder_of_this_process(folder: &TempFolder, created: u64) -> Recorder {
        let pid = NonZeroU32::new(std::process::id()).unwrap();
        let names = SegmentNames {
            folder: folder.path().to_owned(),
            id: LogId::Core {
                pid,
                generation: NonZeroU32::MIN,
            },
        };
        let first = verbatim_win32::segment::create_new(&names.path(NonZeroU32::MIN)).unwrap();
        let sink = Segments::start(first, names.clone()).unwrap();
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
        Recorder::start(
            Box::new(sink),
            Box::new(verbatim_recording::memory::MemoryStore::default()),
            names.id,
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
        .unwrap()
    }

    /// A log as [`log_of_this_process`] leaves, of a process that has
    /// ended, grown past its first segment: the paths of its two.
    fn grown_log(folder: &TempFolder) -> [PathBuf; 2] {
        let recorder = recorder_of_this_process(folder, created().saturating_sub(1));
        let paths = [1, 2].map(|segment| {
            let pid = std::process::id();
            folder.path().join(format!("core-{pid}-1-{segment}.jsonl"))
        });
        // Past the half at which the next segment is asked for.
        let _ = recorder.send("x".repeat(SEGMENT_BYTES * 15 / 16));
        // A line that does not fit the first is lost until the second is
        // ready.
        let line = "y".repeat(SEGMENT_BYTES / 8);
        let begun = |path: &Path| {
            let mut byte = [0];
            std::fs::File::open(path)
                .and_then(|mut file| file.read_exact(&mut byte))
                .is_ok_and(|()| byte != [0])
        };
        for _ in 0..1000 {
            let _ = recorder.send(&line);
            if begun(&paths[1]) {
                drop(recorder);
                return paths;
            }
        }
        panic!("the log never grew");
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
    /// after the join.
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
                |folder| {
                    let folder = folder.path();
                    std::fs::write(folder.join("video.mp4"), "joined").unwrap();
                    if unsealable {
                        std::fs::write(folder.join("markers.jsonl"), "").unwrap();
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
                .is_err_and(|why| why.contains("markers.jsonl has no table")),
            "{failed:?}"
        );
        let account = std::fs::read_to_string(folder.path().join("recorder.jsonl")).unwrap();
        assert!(account.contains("markers.jsonl has no table"), "{account}");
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

    /// A recording process that is gone after it sealed the folder and
    /// deleted the first segment of a log leaves a sealed recording:
    /// `--finalize` deletes the rest and says that it is sealed.
    #[test]
    fn a_folder_sealed_by_a_process_gone_as_it_deleted_is_finished() {
        let folder = TempFolder::new("finalize-gone-deleting");
        let [first, second] = grown_log(&folder);
        // Kept from its deletion, so that only the first is deleted.
        let kept = held(&second);
        assert_eq!(super::finalize_command(folder.path()), Ok(()));
        drop(kept);
        let done = folder.path().join("recorder.jsonl");
        std::fs::rename(&done, folder.path().join("recorder.jsonl.part")).unwrap();
        assert!(!first.exists() && second.exists());

        assert_eq!(super::finalize_command(folder.path()), Ok(()));
        let account = account(&folder);
        assert!(!account.contains("failed"), "{account}");
        assert_eq!(extra(&folder), Vec::<String>::new());
        assert_eq!(listed(&folder), Vec::<String>::new());
    }

    /// A segment another program holds as the folder is sealed stays, named
    /// as left over and not as unlisted, and the folder is sealed; so it is
    /// however often `--finalize` runs, until the segment can be deleted.
    #[test]
    fn a_segment_held_open_is_left_over_in_a_sealed_folder() {
        let folder = TempFolder::new("finalize-held");
        let [_, second] = grown_log(&folder);
        let name = second.file_name().unwrap().to_str().unwrap().to_owned();
        let kept = held(&second);
        for _ in 0..2 {
            assert_eq!(super::finalize_command(folder.path()), Ok(()));
            let account = account(&folder);
            assert!(!account.contains("failed"), "{account}");
            assert!(account.contains(&name), "{account}");
            assert_eq!(extra(&folder), [name.as_str()]);
            assert_eq!(listed(&folder), Vec::<String>::new());
            std::fs::remove_file(folder.path().join("recorder.jsonl")).unwrap();
        }
        drop(kept);
        assert_eq!(super::finalize_command(folder.path()), Ok(()));
        assert!(!account(&folder).contains(&name));
        assert_eq!(extra(&folder), Vec::<String>::new());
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
