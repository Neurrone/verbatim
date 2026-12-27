//! `verbatim-guardian.exe`: Verbatim's guardian (ADR 0010, "The guardian").
//! It holds the session's single instance, starts the rewrite's Core
//! (`verbatim-core-rewrite.exe`, beside it) in a kill-on-close generation
//! job, judges Core's exits and hangs, restarts it under the restart
//! breaker, writes Core's dumps from outside, and follows the end of the
//! session. It judges Core's thread by the Core activity limit
//! (`verbatim_model::CORE_ACTIVITY_LIMIT`) from Core's start, and takes
//! `--record <detailed|video> --record-folder <folder>`, which records the
//! run. It also starts and stops a recording as Core asks on their private pipe
//! (`recording.rs`), and a recording holds the facts of its judging, for
//! debugging (`lines.rs`).
//!
//! It is `verbatim-guardian.exe` until it is renamed `verbatim.exe`
//! (`docs/roadmap/resilience.md`); its image check compares the
//! launch's own path, so the name changes nothing in its rules.
//!
//! Tier: Windows-specific; it depends on `verbatim-log`, `verbatim-process`, `verbatim-win32` and `verbatim-i18n`, and holds no COM, UI Automation or third-party native code. It is the session's first process; Core is its child. Start reading at `run.rs`, with the judging in `logic.rs`, which has no Windows call and is tested over scripted events.
//!
//! - Every Windows call it makes is in `verbatim_process::guardian`, and the only unsafe code here is the clock's hand-on at the start of `main`.

#![cfg_attr(test, allow(clippy::wildcard_enum_match_arm))]
#![deny(unsafe_code)]

mod launch;
mod lines;
mod logic;
mod recording;
mod run;

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use verbatim_log::Category;
use verbatim_process::guardian::pipe::instance_name;
use verbatim_process::guardian::window::on_console_close;
use verbatim_process::log::{self, LogFolder};
use verbatim_process::recording::args::{Record, check_folder};
use verbatim_process::report_error;
use verbatim_process::session::Station;
use verbatim_process::start_fault;
use verbatim_recording::recorder;

use crate::launch::{Failure, Launch, Met};
use crate::run::{Flag, Options, clear_flag, raise_flag};

/// Core's executable, beside the guardian's.
const CORE: &str = "verbatim-core-rewrite.exe";

/// The environment variable that leaves the screen reader flag alone, for
/// the guardian's tests, which must not change it while the user may run
/// another screen reader.
const LEAVE_FLAG: &str = "VERBATIM_GUARDIAN_LEAVE_FLAG";

/// A debug build's suffix to the instance pipe's name, so that a test's
/// guardian holds an instance of its own beside a running Verbatim; a
/// release build reads none.
const TEST_INSTANCE: &str = "VERBATIM_GUARDIAN_TEST_INSTANCE";

/// A debug build's folder for Core's dumps, in place of `dumps` beside the
/// executable, for a test that reads them; a release build reads none.
const TEST_DUMPS: &str = "VERBATIM_GUARDIAN_TEST_DUMPS";

/// A debug build's folder to make `logs` in, in place of the executable's, so
/// that a test's launches are pruned by no other test's beside it; a release
/// build reads none (Claude, 2026-12-24).
const TEST_LOGS: &str = "VERBATIM_GUARDIAN_TEST_LOGS";

/// A debug build's value of the variable `name`, which a release build
/// never reads.
fn test_setting(name: &str) -> Option<std::ffi::OsString> {
    if cfg!(debug_assertions) {
        std::env::var_os(name).filter(|value| !value.is_empty())
    } else {
        None
    }
}

fn main() -> ExitCode {
    // First, so that no moment of the guardian's life lets a Low-integrity
    // process terminate, wait on or query it; Core and the readers are
    // labelled as they are created (`verbatim_process::launch`). A
    // failure is a warning: the guardian runs on with its default label
    // (Claude, 2026-12-20).
    let labelled = verbatim_win32::integrity::ProcessLabel::own()
        .and_then(|label| label.set_on_this_process());
    let loaded = since_created();
    log::write_panics();
    #[expect(
        unsafe_code,
        reason = "the environment is changed before any thread starts"
    )]
    // SAFETY: first thing in `main`, before any thread starts: the
    // guardian, Core and every child share one clock offset.
    let handed = unsafe { verbatim_process::clock::hand_on() };
    if let Err(error) = handed {
        report_error!("Verbatim cannot start: {error}");
        return ExitCode::FAILURE;
    }
    // The recording's flags are parsed first: a refused launch touches
    // nothing, neither a folder nor the running Verbatim.
    let (record, rest) = match Record::take(std::env::args_os().skip(1).collect()) {
        Ok(taken) => taken,
        Err(refused) => {
            report_error!("Verbatim cannot start: {refused}");
            return ExitCode::FAILURE;
        }
    };
    // A debug build's start fault, under `guardian:`: its one is `panic`,
    // a panic once its log has started.
    let fault = match start_fault::read(start_fault::Taker::Guardian, &[("panic", ())]) {
        Ok(fault) => fault,
        Err(refused) => {
            report_error!("Verbatim cannot start: {refused}");
            return ExitCode::FAILURE;
        }
    };
    if let Record::On { folder, .. } = &record
        && let Err(refused) = check_folder(folder)
    {
        report_error!("Verbatim cannot start: {refused}");
        return ExitCode::FAILURE;
    }
    let Ok(own) = std::env::current_exe() else {
        report_error!("Verbatim cannot find its own executable");
        return ExitCode::FAILURE;
    };
    let Some(folder) = own.parent().map(std::path::Path::to_path_buf) else {
        report_error!("Verbatim cannot find its own folder");
        return ExitCode::FAILURE;
    };
    // What the launch meets goes to the standard error it was given, and into
    // the log once it is the guardian. One that does not become it neither
    // makes a folder nor removes one.
    let mut met = Met::default();
    if let Err(error) = labelled {
        met.warning(format!(
            "the guardian's process label could not be set; starting error={error}"
        ));
    }
    match check_interactive_session() {
        Ok(None) => {}
        Ok(Some(error)) => met.warning(format!(
            "this process's window station could not be read; starting error={error}"
        )),
        Err(refusal) => {
            report_error!("Verbatim cannot start: {refusal}");
            return ExitCode::FAILURE;
        }
    }
    let name = match instance_name() {
        Ok(name) => match test_setting(TEST_INSTANCE) {
            Some(suffix) => format!("{name}-{}", suffix.display()),
            None => name,
        },
        Err(error) => {
            Failure::Unnamed(error).tell();
            return ExitCode::FAILURE;
        }
    };
    let (pipe, met) = match launch::launch(&name, &own, met) {
        Launch::Guardian(pipe, met) => (pipe, met),
        Launch::Failed => return ExitCode::FAILURE,
    };
    start_log(&test_setting(TEST_LOGS).map_or_else(|| folder.clone(), PathBuf::from));
    met.log();
    for argument in rest {
        verbatim_log::warning!(
            Category::Processes,
            ?argument,
            "an argument the guardian does not know is passed over"
        );
    }
    verbatim_log::info!(
        Category::Processes,
        version = env!("CARGO_PKG_VERSION"),
        ?loaded,
        logging = ?since_created(),
        "Verbatim's guardian starting"
    );
    assert!(fault.is_none(), "the guardian's fault: a panic on purpose");
    let recording = recording::start(record, &folder);
    verbatim_process::error_reporting::keep_away();
    let flag = if std::env::var_os(LEAVE_FLAG).is_some() {
        Flag::Leave
    } else {
        Flag::Raise
    };
    raise_flag(flag);
    if let Err(error) = on_console_close(clear_flag) {
        verbatim_log::warning!(
            Category::Processes,
            %error, "the console's close cannot clear the screen reader flag"
        );
    }
    let options = |recording| Options {
        core: folder.join(CORE),
        dumps: test_setting(TEST_DUMPS).map_or_else(|| folder.join("dumps"), PathBuf::from),
        recording,
    };
    let ended = recording.and_then(|recording| run::run(pipe, options(recording)));
    clear_flag();
    let code = match ended {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            verbatim_log::error!(
                Category::Processes,
                %error, "the guardian failed; Verbatim exits"
            );
            ExitCode::FAILURE
        }
    };
    log::finish(recorder::quit());
    code
}

/// How long ago Windows created this process; `None` where it does not say.
/// The guardian's first line gives it twice: as `main` begins, before
/// anything of Verbatim's but its label, and once its log has started, by when
/// a Verbatim it replaces has exited. A start held for seconds so says whether
/// it was held before `main` or after.
fn since_created() -> Option<std::time::Duration> {
    use verbatim_process::guardian::job::{ProcessHandle, system_time};
    let created = ProcessHandle::own().and_then(|own| own.created()).ok()?;
    let ago = system_time().checked_sub(created)?;
    Some(std::time::Duration::from_nanos(ago.saturating_mul(100)))
}

/// Starts the guardian's log, in the launch's folder in `parent`, which is the
/// executables' own but in a test ([`TEST_LOGS`]), made and pruned here, once, before any Core starts, and
/// handed to each Core generation (ADR 0011, "Logging and latency"). From here the guardian's standard error is the launch's
/// `verbatim.log`, which Core and the recording process inherit, or still
/// the one it was given when the folder or the file could not be made.
fn start_log(parent: &Path) {
    let (logs, unmade) = match verbatim_process::make_launch_logs(parent) {
        Ok(path) => (LogFolder::Folder(path), None),
        Err(error) => (LogFolder::Unmade, Some(error)),
    };
    let unsaved = match &logs {
        LogFolder::Folder(path) => verbatim_process::write_errors_to(path).err(),
        LogFolder::Unmade => None,
    };
    #[expect(
        unsafe_code,
        reason = "the environment is changed before any thread starts"
    )]
    // SAFETY: no thread has started yet: the launch starts none, and the
    // log's writer starts below.
    unsafe {
        std::env::set_var(log::FOLDER_VARIABLE, logs.value());
    };
    log::start(log::ProcessName::guardian(), None, log::Chosen::from_env());
    if let Some(error) = unmade {
        verbatim_log::warning!(
            Category::Processes,
            %error, "the launch's log folder could not be made; no process has a log file"
        );
    }
    if let Some(error) = unsaved {
        verbatim_log::warning!(
            Category::Processes,
            %error, "the launch's log file could not be opened; the guardian, Core and the recording process write to standard error"
        );
    }
}

/// Refuses a session no screen reader can work in: one whose window station
/// is not interactive. A station that cannot be read is not known to be a
/// service's, so the start goes on, and the error is given to be logged.
fn check_interactive_session() -> Result<Option<String>, String> {
    let session = verbatim_process::session::current()
        .map_err(|error| format!("could not read this process's session: {error}"))?;
    match session.station {
        Station::Interactive => Ok(None),
        Station::Unread(error) => Ok(Some(error.to_string())),
        Station::NotInteractive => Err(format!(
            "this process's window station is not interactive (session {}), so no screen reader can work here. It was probably started from a non-interactive context such as WinRM, PowerShell Direct, or a service, rather than from the signed-in user's desktop.",
            session.id
        )),
    }
}
