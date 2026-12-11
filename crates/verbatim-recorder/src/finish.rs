//! Finalizing a folder (`docs/design/recording.md`, section 7.3, steps 2
//! to 5): each log's process parsed as ended, running or unknown; the
//! running waited for until one deadline; each ended log finalized with its
//! exit code; the folder sealed once every log is; and the account written
//! into the token and renamed `recorder.jsonl`.

use std::collections::BTreeMap;
use std::num::NonZeroU32;
use std::path::Path;
use std::time::{Duration, Instant};

use verbatim_process::ExitRead;
use verbatim_process::guardian::job::{Access, ProcessHandle};
use verbatim_recording::account::{Account, By, LogOutcome, Logs, Outcome, Seal};
use verbatim_recording::finalize::finalize;
use verbatim_recording::ids::LogId;
use verbatim_recording::line::{Exit, ExitLine, Got, Kind};
use verbatim_recording::load::{Log, holds_nothing, load_files, segment_files};
use verbatim_recording::seal::seal_folder;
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
                ExitRead::Exited(_) => ProcessState::Ended,
                ExitRead::Unread(error) => {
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

/// The time by which sealing must start.
#[derive(Clone, Copy, Debug)]
pub enum Bound {
    /// The recording process's bound: once it has passed, the logs are
    /// left finalized and unsealed, and the account says so.
    Until(Instant),
    /// The finalize command's, which has no bound.
    None,
}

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
    Loaded(Log),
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
    Ok(logs
        .into_iter()
        .map(|(id, files)| {
            let read = match load_files(id, &files) {
                Ok(log) => Read::Loaded(log),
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

/// The exit codes the logs hold, by process id and creation time: the
/// guardian writes Core's, and Core its readers'.
fn exits<'a>(logs: impl Iterator<Item = &'a Log>) -> BTreeMap<(NonZeroU32, u64), u32> {
    logs.flat_map(|log| &log.lines)
        .filter_map(|numbered| match &numbered.line.kind {
            // An exit whose code or creation time was unread is no code:
            // its end stays unknown.
            Kind::Exit(ExitLine {
                pid,
                created: Got::Read(created),
                code: Got::Read(code),
            }) => Some(((*pid, *created), *code)),
            Kind::Exit(ExitLine { .. })
            | Kind::Process(_)
            | Kind::Thread(_)
            | Kind::Call(_)
            | Kind::Answer(_)
            | Kind::Release(_)
            | Kind::Callback(_)
            | Kind::Send(_)
            | Kind::Take(_)
            | Kind::Receive(_)
            | Kind::Clock(_)
            | Kind::Due(_)
            | Kind::Panic(_)
            | Kind::Gap(_)
            | Kind::Stopped(_)
            | Kind::Cut(_)
            | Kind::End(_)
            | Kind::Key(_)
            | Kind::Speech(_)
            | Kind::Synth(_)
            | Kind::Device(_)
            | Kind::Pass(_)
            | Kind::Generation(_) => None,
        })
        .collect()
}

/// How the guardian's own exit is learnt: from its handle while the
/// recording process holds it, else from no log.
pub enum GuardianExit<'a> {
    /// The recording process holds the guardian's handle.
    Held(&'a ProcessHandle),
    /// The finalize command, which holds none.
    NotHeld,
}

/// Finalizes every log of `folder` whose process has ended, waiting for the
/// running ones as `running` says, and seals the folder if every log is:
/// the account, as JSON. Refusing, a running or unknown process refuses
/// the whole folder, finalizing nothing.
pub fn finalize_logs(
    folder: &Path,
    guardian: &GuardianExit<'_>,
    running: Running,
    bound: Bound,
) -> Result<Logs, String> {
    let read = read_logs(folder)?;
    let codes = exits(read.iter().filter_map(|(_, read)| match read {
        Read::Loaded(log) => Some(log),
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
    let passed = match bound {
        Bound::Until(by) => Instant::now() >= by,
        Bound::None => false,
    };
    let seal = if passed {
        Seal::Failed("the recording process's bound passed before sealing".to_owned())
    } else if all {
        match seal_folder(folder) {
            Ok(path) => Seal::Sealed(path.display().to_string()),
            Err(error) => Seal::Failed(error.to_string()),
        }
    } else {
        Seal::Failed("a log was left unfinalized".to_owned())
    };
    Ok(Logs::Finished { logs, seal })
}

/// A log's exit code: the guardian's from its handle, any other's from the
/// guardian's log.
fn exit_of(
    id: LogId,
    process: Option<&(NonZeroU32, u64)>,
    codes: &BTreeMap<(NonZeroU32, u64), u32>,
    guardian: &GuardianExit<'_>,
) -> Exit {
    match (id, guardian) {
        (LogId::Guardian, GuardianExit::Held(handle)) => match handle.exit() {
            ExitRead::Exited(code) => Exit::Code(code),
            ExitRead::Running | ExitRead::Unread(_) => Exit::Unknown,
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
    let finished = || Err(format!("{} is finished already", folder.display()));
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
    let logs = finalize_logs(folder, &GuardianExit::NotHeld, Running::Refuse, Bound::None)?;
    let join = crate::join::join(folder, crate::join::JOIN_LIMIT);
    let account = Account {
        by: By::FinalizeCommand,
        logs,
        video: join,
    };
    write_account(token, &account, &done)
}

/// Writes `account` into the token and renames it `recorder.jsonl`.
pub fn write_account(token: Token, account: &Account, done: &Path) -> Result<(), String> {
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
            names.id,
            &header,
            ProcessStart {
                pid,
                image: Utf16::from("core.exe"),
                created,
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
