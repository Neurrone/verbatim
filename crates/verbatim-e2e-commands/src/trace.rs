//! `cargo xtask trace start` and `cargo xtask trace stop`: record a Windows
//! Performance Recorder trace of the CPU's scheduling (WPR's built-in CPU
//! profile: context switches and ready threads), which
//! a change's measurement uses to
//! attribute each slow hand-off to
//! its cause and to check that raised thread priorities never keep
//! Verbatim's GUI thread waiting.
//!
//! WPR needs administrator rights. `vm/scripts/Register-VerbatimTraceTask.ps1`,
//! run once elevated, registers the tasks that run it as SYSTEM, which
//! this user may start; `start` starts the first and `stop` the second, and each
//! waits for the file its task writes its result in. The traces are kept in
//! [`TRACE_DIR`], which the user may read and delete in.
//!
//! Windows makes the recording, so it goes on when the command that started it
//! is ended. The start task therefore starts a third, which throws the recording
//! away after a limit; `start` refuses a task that was registered without one
//! ([`limit`]).
//!
//! Windows makes one recording at a time, and a start throws away the one there
//! is. So both are refused while a command runs scenarios in this checkout
//! ([`BatchLock`]), which can be making its own; once that command has ended,
//! however it ended, `stop` stops what it left. Nothing tells one checkout of
//! another's recording, so a start in one throws away a trace another is making.

use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::thread;
use std::time::{Duration, Instant};

use crate::batch_lock::BatchLock;

/// Must match `$startName` in `vm/scripts/Register-VerbatimTraceTask.ps1`.
const START_TASK: &str = "Verbatim trace start";

/// Must match `$stopName` in the same script.
const STOP_TASK: &str = "Verbatim trace stop";

/// Must match `$traceDir` in the same script.
const TRACE_DIR: &str = r"C:\ProgramData\Verbatim\Traces";

/// The file in [`TRACE_DIR`] where the start task writes WPR's exit code.
const LAST_START: &str = "last-start.txt";

/// The file there where the stop task writes the trace's path, then WPR's exit
/// code.
const LAST_TRACE: &str = "last-trace.txt";

/// What stands before the limit's seconds in the start task's description.
const LIMIT: &str = " Ends after ";

/// What registers the tasks.
const REGISTER: &str =
    "from an elevated PowerShell with vm\\scripts\\Register-VerbatimTraceTask.ps1";

/// How long WPR is given to start, or to stop and write the trace, which
/// for a long verbose trace takes a while.
const TASK_TIMEOUT: Duration = Duration::from_secs(300);

const POLL: Duration = Duration::from_millis(250);

/// Entry point for `cargo xtask trace <start|stop>`.
pub(crate) fn run(args: &[String]) -> ExitCode {
    let result = match args.first().map(String::as_str) {
        Some("start") => by_hand(&xtask::workspace_root().join("target"), start),
        Some("stop") => by_hand(&xtask::workspace_root().join("target"), stop)
            .map(|trace| format!("trace written to {}", trace.display())),
        Some("waits") => return waits(&args[1..]),
        Some("scenario") => return crate::perf::trace_scenario(&args[1..]),
        _ => Err(
            "usage: cargo xtask trace <start|stop|waits <trace.etl> [process.exe ...]|scenario <name> ...>"
                .to_owned(),
        ),
    };
    match result {
        Ok(message) => {
            println!("xtask trace: {message}");
            ExitCode::SUCCESS
        }
        Err(message) => {
            eprintln!("xtask trace: {message}");
            ExitCode::FAILURE
        }
    }
}

/// Does `what`, a start or a stop asked for by hand, unless a command that runs
/// scenarios holds the lock in the folder `target`; holds it until done, so that
/// none begins meanwhile.
fn by_hand<Done>(
    target: &Path,
    what: impl FnOnce() -> Result<Done, String>,
) -> Result<Done, String> {
    let _batch = BatchLock::take(target)?;
    what()
}

/// `cargo xtask trace waits <trace.etl> [process.exe ...]`: how long each
/// thread of Verbatim's processes, or of the processes named, waited ready
/// to run, read from the trace by `verbatim-trace-waits`.
fn waits(args: &[String]) -> ExitCode {
    let status = Command::new(env!("CARGO"))
        .args(["run", "--release", "-p", "verbatim-trace-waits", "--"])
        .args(args)
        .status();
    match status {
        Ok(status) if status.success() => ExitCode::SUCCESS,
        Ok(status) => {
            eprintln!("xtask trace: reading the trace failed ({status})");
            ExitCode::FAILURE
        }
        Err(error) => {
            eprintln!("xtask trace: could not run cargo: {error}");
            ExitCode::FAILURE
        }
    }
}

/// Starts the recording, and says when it ends. One that may have begun before
/// an error is stopped; where the task was never started, whatever is being
/// recorded is somebody else's.
pub(crate) fn start() -> Result<String, String> {
    let limit = limit()?;
    let asked = ask(START_TASK, LAST_START);
    let begun = |asked: Asked| {
        let [code] = asked.result()?;
        wpr_succeeded(&code).map_err(|error| format!("WPR did not start: {error}"))
    };
    or_stopped(asked, begun, || stop().map(|trace| delete(&trace)))?;
    Ok(format!(
        "WPR is recording the CPU profile. `cargo xtask trace stop` writes the trace; \
         after {} seconds Windows throws it away",
        limit.as_secs()
    ))
}

/// Stops the recording, and gives the trace's path.
pub(crate) fn stop() -> Result<PathBuf, String> {
    let [file, code] = ask(STOP_TASK, LAST_TRACE)?.result()?;
    wpr_succeeded(&code).map_err(|error| {
        format!("WPR could not write {file}: {error}; a recording that reached its limit is gone")
    })?;
    Ok(PathBuf::from(file))
}

/// What `begun` says of the start that was `asked` for, or its error once `stop`
/// has ended what may have begun. One that could not be asked for began nothing,
/// and nothing is stopped.
fn or_stopped<Asked>(
    asked: Result<Asked, String>,
    begun: impl FnOnce(Asked) -> Result<(), String>,
    stop: impl FnOnce() -> Result<(), String>,
) -> Result<(), String> {
    begun(asked?).map_err(|error| match stop() {
        Ok(()) => format!("{error}\nWhat had been recorded is stopped and deleted"),
        Err(unstopped) => format!("{error}\nThe stop after it: {unstopped}"),
    })
}

/// Whether WPR ended with `code` 0.
fn wpr_succeeded(code: &str) -> Result<(), String> {
    match code {
        "0" => Ok(()),
        code => Err(format!("exit code {code}")),
    }
}

/// How long Windows lets a recording last, from the start task as it is
/// registered: an error when it is not, or has no limit, having been registered
/// by an older script.
pub(crate) fn limit() -> Result<Duration, String> {
    let output = Command::new("schtasks")
        .args(["/Query", "/TN", START_TASK, "/XML"])
        .output()
        .map_err(|error| format!("could not run schtasks: {error}"))?;
    if !output.status.success() {
        return Err(format!(
            "could not read the task '{START_TASK}': {}\nRegister it once {REGISTER}",
            String::from_utf8_lossy(&output.stderr).trim()
        ));
    }
    limit_in(&String::from_utf8_lossy(&output.stdout)).ok_or_else(|| {
        format!(
            "the task '{START_TASK}' is an older one, whose recording nothing ends \
             when this command is stopped. Register it again {REGISTER}"
        )
    })
}

/// The limit that a task's definition says it has.
fn limit_in(definition: &str) -> Option<Duration> {
    let (_, after) = definition.rsplit_once(LIMIT)?;
    let (seconds, _) = after.split_once(" seconds")?;
    seconds.parse().ok().map(Duration::from_secs)
}

/// A task that was started, whose result is to come.
struct Asked {
    /// The task's name.
    name: &'static str,
    /// Where it writes its result.
    path: PathBuf,
}

/// Starts the task `name`, which writes its result to `file`. An earlier run's is
/// deleted first, so none can be taken for this one's. An error is of a task that
/// did not start.
fn ask(name: &'static str, file: &str) -> Result<Asked, String> {
    let path = Path::new(TRACE_DIR).join(file);
    clear(&path)?;
    run_task(name)?;
    Ok(Asked { name, path })
}

impl Asked {
    /// The lines of its result, waited for.
    fn result<const LINES: usize>(self) -> Result<[String; LINES], String> {
        let Self { name, path } = self;
        let deadline = Instant::now() + TASK_TIMEOUT;
        loop {
            // Unreadable while the task still makes or writes it.
            let text = std::fs::read_to_string(&path).unwrap_or_default();
            if let Some(lines) = whole(&text) {
                return Ok(lines);
            }
            if Instant::now() >= deadline {
                return Err(format!(
                    "the task '{name}' wrote no result to {} within {} seconds",
                    path.display(),
                    TASK_TIMEOUT.as_secs()
                ));
            }
            thread::sleep(POLL);
        }
    }
}

/// Deletes the result at `path`, if there is one.
fn clear(path: &Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(error) => Err(format!("could not delete {}: {error}", path.display())),
    }
}

/// The lines of a result, once all of them are written, each with its end.
fn whole<const LINES: usize>(text: &str) -> Option<[String; LINES]> {
    let text = text.trim_start_matches('\u{feff}');
    let lines: Vec<String> = text
        .split_inclusive('\n')
        .filter(|line| line.ends_with('\n'))
        .map(|line| line.trim().to_owned())
        .collect();
    lines.try_into().ok()
}

/// Deletes `trace` and the `.NGENPDB` folder WPR writes beside it: a trace
/// grows by about 20 MB a second, so none is kept once read.
pub(crate) fn delete(trace: &Path) {
    if let Err(error) = std::fs::remove_file(trace) {
        eprintln!("xtask trace: could not delete {}: {error}", trace.display());
    }
    let mut symbols = trace.as_os_str().to_owned();
    symbols.push(".NGENPDB");
    let _ = std::fs::remove_dir_all(std::path::PathBuf::from(symbols));
}

/// Starts the registered task `name`, explaining how to register it when
/// that fails.
fn run_task(name: &str) -> Result<(), String> {
    let output = Command::new("schtasks")
        .args(["/Run", "/TN", name])
        .output()
        .map_err(|error| format!("could not run schtasks: {error}"))?;
    if output.status.success() {
        return Ok(());
    }
    Err(format!(
        "could not start the task '{name}': {}\nRegister it once {REGISTER}",
        String::from_utf8_lossy(&output.stderr).trim()
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The start task's limit is read from its definition; one registered by the
    /// script that gave it none has none.
    #[test]
    fn a_task_registered_without_a_limit_is_told_apart() {
        let definition = |more: &str| {
            format!(
                "<RegistrationInfo>\r\n<Description>Starts a WPR CPU trace for cargo xtask \
                 trace start, for someone.{more}</Description>\r\n</RegistrationInfo>"
            )
        };
        assert_eq!(limit_in(&definition("")), None);
        assert_eq!(
            limit_in(&definition(" Ends after 300 seconds.")),
            Some(Duration::from_secs(300))
        );
    }

    /// The script writes what the command reads.
    #[test]
    fn the_script_names_what_the_command_reads() {
        let script = xtask::workspace_root().join(r"vm\scripts\Register-VerbatimTraceTask.ps1");
        let script = std::fs::read_to_string(script).expect("the script");
        let limit = format!("for $User.{LIMIT}$limitSeconds seconds.");
        for text in [
            START_TASK, STOP_TASK, TRACE_DIR, LAST_START, LAST_TRACE, &limit,
        ] {
            assert!(script.contains(text), "{text}");
        }
    }

    /// A start that failed or was not heard of in time stops what may have
    /// begun, and says both; one that succeeded stops nothing, nor does one that
    /// could not be asked for, when the recording there is is another's.
    #[test]
    fn a_start_that_fails_is_stopped() {
        let never = || panic!("stopped a recording that is not its own");
        or_stopped(Ok(()), Ok, never).expect("begun");
        let unasked = or_stopped(Err("access denied".to_owned()), |()| Ok(()), never);
        assert_eq!(unasked, Err("access denied".to_owned()));
        let mut stopped = 0;
        let failed = or_stopped(
            Ok(()),
            |()| Err("no result".to_owned()),
            || {
                stopped += 1;
                Err("not recording".to_owned())
            },
        );
        assert_eq!(stopped, 1);
        let failed = failed.expect_err("failed");
        assert!(failed.contains("no result") && failed.contains("not recording"));
    }

    /// A trace is neither started nor stopped by hand while a batch runs, and is
    /// once the command that ran it has ended.
    #[test]
    fn a_trace_by_hand_is_refused_while_a_batch_runs() {
        let target = verbatim_test_temp::TempFolder::new("xtask-trace-by-hand");
        let batch = BatchLock::take(&target).expect("free");
        let refused = by_hand(&target, || -> Result<(), String> {
            panic!("reached the batch's recording")
        });
        let refused = refused.expect_err("held");
        assert!(refused.starts_with("another command"), "{refused}");
        drop(batch);
        by_hand(&target, || Ok(())).expect("free again");
    }

    /// A result is read once the task has written all of it.
    #[test]
    fn a_result_is_read_whole_or_not_at_all() {
        let path = r"C:\ProgramData\Verbatim\Traces\verbatim-1.etl";
        let written = format!("\u{feff}{path}\r\n-12\r\n");
        assert_eq!(whole(&written), Some([path.to_owned(), "-12".to_owned()]));
        for part in [
            "",
            "\u{feff}C:\\Prog",
            "\u{feff}C:\\x.etl\r\n",
            "\u{feff}C:\\x.etl\r\n-1",
        ] {
            assert_eq!(whole::<2>(part), None, "{part:?}");
        }
    }

    /// A result an earlier run left is gone before the task is asked for one,
    /// and none left is no error.
    #[test]
    fn an_earlier_result_is_deleted() {
        let folder = verbatim_test_temp::TempFolder::new("xtask-trace-result");
        let path = folder.join(LAST_START);
        std::fs::write(&path, "0\r\n").expect("an earlier result");
        clear(&path).expect("deleted");
        assert!(!path.exists());
        clear(&path).expect("none to delete");
    }
}
