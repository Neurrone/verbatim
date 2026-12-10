//! Finalizing a folder (`docs/design/recording.md`, section 7.3, steps 2
//! to 5): each log's process parsed as ended, running or unknown; the
//! running waited for until one deadline; each ended log finalized with its
//! exit code; the folder sealed once every log is; and the account written
//! into the token and renamed `recorder.jsonl`.

use std::collections::BTreeMap;
use std::num::NonZeroU32;
use std::path::Path;
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use verbatim_process::ExitRead;
use verbatim_process::guardian::job::{Access, ProcessHandle};
use verbatim_recording::finalize::finalize;
use verbatim_recording::ids::LogId;
use verbatim_recording::line::{Exit, ExitLine, Kind};
use verbatim_recording::load::{Folder, load_folder};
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
        Ok(process) => match (process.created(), process.exit()) {
            (Ok(made), _) if made != created => ProcessState::Ended,
            (Ok(_), ExitRead::Running) => ProcessState::Running(process),
            (Ok(_), ExitRead::Exited(_) | ExitRead::Unread(_)) => ProcessState::Ended,
            (Err(error), _) => {
                ProcessState::Unknown(format!("its creation time is unread: {error}"))
            }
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

/// Each log's process, from its `process` line.
fn processes(folder: &Folder) -> Vec<(LogId, Named)> {
    folder
        .logs
        .iter()
        .map(|log| {
            let started = log.lines.first().map(|first| &first.line.kind);
            let process = match started {
                Some(Kind::Process(process)) => Ok((process.pid, process.created)),
                Some(_) | None => Err("its first line is no process line".to_owned()),
            };
            (log.id, process)
        })
        .collect()
}

/// The exit codes the guardian's log and Core's hold, by process id and
/// creation time: the guardian writes Core's, and Core its readers'.
fn exits(folder: &Folder) -> BTreeMap<(NonZeroU32, u64), u32> {
    folder
        .logs
        .iter()
        .filter(|log| matches!(log.id, LogId::Guardian | LogId::Core { .. }))
        .flat_map(|log| &log.lines)
        .filter_map(|numbered| match &numbered.line.kind {
            Kind::Exit(ExitLine { pid, created, code }) => Some(((*pid, *created), *code)),
            Kind::Process(_)
            | Kind::Thread(_)
            | Kind::Call(_)
            | Kind::Answer(_)
            | Kind::Release(_)
            | Kind::Callback(_)
            | Kind::Send(_)
            | Kind::Take(_)
            | Kind::Receive(_)
            | Kind::Clock(_)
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
) -> Result<Value, String> {
    let loaded =
        load_folder(folder).map_err(|error| format!("the folder could not be loaded: {error}"))?;
    let codes = exits(&loaded);
    let mut states: Vec<(LogId, Named, ProcessState)> = processes(&loaded)
        .into_iter()
        .map(|(id, process)| {
            let state = match &process {
                Ok((pid, created)) => probe(*pid, *created),
                Err(why) => ProcessState::Unknown(why.clone()),
            };
            (id, process, state)
        })
        .collect();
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
    let mut logs = Vec::new();
    let mut all = true;
    for (id, process, state) in states {
        let outcome = match state {
            ProcessState::Ended => {
                let exit = exit_of(id, process.as_ref().ok(), &codes, guardian);
                match finalize(folder, id, exit, verbatim_process::clock::now_us()) {
                    Ok(done) => {
                        json!({"log": id.to_string(), "finalized": format!("{done:?}"), "exit": format!("{exit:?}")})
                    }
                    Err(error) => {
                        all = false;
                        json!({"log": id.to_string(), "left": error.to_string()})
                    }
                }
            }
            ProcessState::Running(_) => {
                all = false;
                json!({"log": id.to_string(), "left": "its process still ran at the deadline"})
            }
            ProcessState::Unknown(why) => {
                all = false;
                json!({"log": id.to_string(), "left": why})
            }
        };
        logs.push(outcome);
    }
    let seal = if all {
        match seal_folder(folder) {
            Ok(path) => json!({"sealed": path.display().to_string()}),
            Err(error) => json!({"failed": error.to_string()}),
        }
    } else {
        json!({"failed": "a log was left unfinalized"})
    };
    Ok(json!({"logs": logs, "seal": seal}))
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
    let token = Token::take(&folder.join("recorder.jsonl.part"), false)
        .map_err(|error| format!("{}: {error}", folder.display()))?;
    if done.exists() {
        return Err(format!("{} is finished already", folder.display()));
    }
    let logs = finalize_logs(folder, &GuardianExit::NotHeld, Running::Refuse)?;
    let join = crate::join::join(folder);
    let account = json!({"finalized_by": "the finalize command", "logs": logs, "video": join});
    write_account(token, &account, &done)
}

/// Writes `account` into the token and renames it `recorder.jsonl`.
pub fn write_account(token: Token, account: &Value, done: &Path) -> Result<(), String> {
    let mut text = account.to_string();
    text.push('\n');
    token
        .finish(text.as_bytes(), done)
        .map_err(|error| format!("{} could not be written: {error}", done.display()))
}

/// The time left of `bound` since `from`.
pub fn left(from: Instant, bound: Duration) -> Instant {
    from.checked_add(bound).unwrap_or(from)
}
