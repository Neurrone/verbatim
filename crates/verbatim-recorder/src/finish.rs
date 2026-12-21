//! Finalizing a folder: each log's process parsed as ended, running or unknown; the
//! running waited for until one deadline; each ended log finalized with its
//! exit code; the folder sealed once every log is and the video is joined,
//! since the seal lists the video; and the account written into the token
//! and renamed `recorder.jsonl`.

use std::collections::BTreeMap;
use std::num::NonZeroU32;
use std::path::Path;
use std::time::{Duration, Instant};

use verbatim_log::{self as log, Category};
use verbatim_process::ExitRead;
use verbatim_process::guardian::job::{Access, ProcessHandle};
use verbatim_recording::account::{Account, By, Join, LogOutcome, Logs, Outcome, Seal};
use verbatim_recording::finalize::{exit_codes, finalize};
use verbatim_recording::ids::LogId;
use verbatim_recording::line::{Exit, Kind};
use verbatim_recording::load::{BLOBS, Log, holds_nothing, load_files, segment_files};
use verbatim_recording_db::seal_folder;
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

/// Finalizes every log of `folder` whose process has ended, waiting for the
/// running ones as `running` says. Refusing, a running or unknown process
/// refuses the whole folder, finalizing nothing.
pub fn finalize_logs(
    folder: &Path,
    guardian: &GuardianExit<'_>,
    running: Running,
) -> Result<Finalized, String> {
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

/// Joins `folder`'s video with `join`, then seals the folder if every log is
/// finalized, and writes the account of `by` into `token`, renamed
/// `recorder.jsonl`: the one order that has the database list the video. A
/// folder that is not sealed keeps every file, and the account and the log
/// say why.
pub fn finish(
    folder: &Path,
    token: Token,
    by: By,
    finalized: Result<Finalized, String>,
    join: impl FnOnce(&Path) -> Join,
) -> Result<(), String> {
    let video = join(folder);
    let logs = match finalized {
        Err(why) => Logs::Failed(why),
        Ok(Finalized { logs, all: false }) => Logs::Finished {
            logs,
            seal: Seal::Failed("a log was left unfinalized".to_owned()),
        },
        Ok(Finalized { logs, all: true }) => Logs::Finished {
            logs,
            seal: match seal_folder(folder) {
                Ok(path) => Seal::Sealed(path.display().to_string()),
                Err(error) => Seal::Failed(error.to_string()),
            },
        },
    };
    if let Logs::Failed(why)
    | Logs::Finished {
        seal: Seal::Failed(why),
        ..
    } = &logs
    {
        log::error!(
            Category::Recording,
            why, folder = %folder.display(), "the recording was not sealed; its folder keeps every file. Once the cause is gone, delete its recorder.jsonl and run verbatim-recorder --finalize on the folder"
        );
    }
    write_account(
        token,
        &Account { by, logs, video },
        &folder.join("recorder.jsonl"),
    )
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
/// is done or still written, and finishes it without waiting.
pub fn finalize_command(folder: &Path) -> Result<(), String> {
    let done = folder.join("recorder.jsonl");
    let finished = || {
        Err(format!(
            "{} is finished already; if its recorder.jsonl says it was not sealed, delete that file once the cause is gone and run this again",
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
    let finalized = finalize_logs(folder, &GuardianExit::NotHeld, Running::Refuse)?;
    finish(
        folder,
        token,
        By::FinalizeCommand,
        Ok(finalized),
        crate::join::join,
    )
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

    use verbatim_process::guardian::job::{Access, ProcessHandle};
    use verbatim_process::recording::segments::{SegmentNames, Segments};
    use verbatim_recording::ids::LogId;
    use verbatim_recording::line::{
        Apartment, Header, ProcessStart, Profile, ThreadRole, ThreadStart, VERSION, VideoStart,
        Windows,
    };
    use verbatim_recording::recorder::Recorder;
    use verbatim_recording::utf16::Utf16;
    use verbatim_test_temp::TempFolder;
    use verbatim_win32::token::Token;

    /// A Core log in `folder` whose `process` line names this test's own
    /// process, with `created` as its creation time, written and left.
    fn log_of_this_process(folder: &TempFolder, created: u64) {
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
        let recorder = Recorder::start(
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
        .unwrap();
        drop(recorder);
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
        assert_eq!(super::finalize_command(folder.path()), Ok(()));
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
    /// file, and its account says why; once the cause is gone and the
    /// account deleted, `--finalize` seals it, with its video listed.
    #[test]
    fn a_seal_that_fails_after_the_join_loses_nothing() {
        let folder = TempFolder::new("finalize-unsealed");
        log_of_this_process(&folder, created().saturating_sub(1));
        let finish = |unsealable: bool| {
            let token = Token::take(&folder.path().join("recorder.jsonl.part"), false).unwrap();
            let finalized = super::finalize_logs(
                folder.path(),
                &super::GuardianExit::NotHeld,
                super::Running::Refuse,
            );
            super::finish(
                folder.path(),
                token,
                super::By::FinalizeCommand,
                finalized,
                |folder| {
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
        assert_eq!(finish(true), Ok(()));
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
