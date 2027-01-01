//! A reader's start, first thing in its binary's `main`, before any thread
//! but its log's writer: the panic hook, the native-exception filter, the log, the run's clock, the command line read
//! once, a debug build's start fault read, the pipes it inherited taken, and the recorder started with the
//! reader's `Start` in its `process` line. A start that fails is logged and
//! ends the process as `StartFailed`.

use std::collections::BTreeSet;
use std::os::windows::io::OwnedHandle;

use verbatim_log::report_error;
use verbatim_log::{self as log, Category};
use verbatim_model::{Origin, Pid};
use verbatim_process::links::arguments::OutpostOptions;
use verbatim_process::links::arguments::rewrite::{Inherited, ListenerLine, OutpostLine};
use verbatim_process::links::start_fault::{self, Taker};
use verbatim_process_record::log::ProcessName;
use verbatim_process_record::recording::start::{Build, Own, Starting};
use verbatim_reading::platform::{ReadsBy, Runs};
use verbatim_recording::line::Apartment;
use verbatim_recording::recorder::Recorder;
use verbatim_recording::start::Start;

use verbatim_process::links::start::{self as starts, Line, Logged};

use super::shell::{start_failed, start_log};

/// A started reader's link to Core: the pipes it inherited, opened for
/// overlapped I/O, and the recorder its start handed out, which the shell
/// runs over.
#[derive(Debug)]
pub struct Started {
    /// Core's pipes: the one the reader reads commands from, then the one
    /// it writes messages to.
    pub(crate) pipes: (OwnedHandle, OwnedHandle),
    /// The process's recorder.
    pub(crate) recorder: &'static Recorder,
    /// What it keeps of its ring, where it is traced.
    pub(crate) own: Option<Own>,
    /// What the reader's traces begin with.
    pub(crate) origin: Origin,
    /// A test's start fault.
    pub(crate) fault: StartFault,
}

impl Started {
    /// The link of a reader that did not start as one, over `pipes`, the
    /// end it reads commands from and the end it writes messages to, both
    /// opened for overlapped I/O, writing by `recorder` and with no start fault,
    /// its traces beginning with `origin`: for a test that serves a root of its
    /// own through the real shell in a child process, whose other ends it
    /// holds as Core (`verbatim-api-matrix`'s `msaa::facts`).
    #[must_use]
    pub fn over(
        pipes: (OwnedHandle, OwnedHandle),
        recorder: &'static Recorder,
        origin: Origin,
    ) -> Self {
        Self {
            pipes,
            recorder,
            own: None,
            origin,
            fault: StartFault::None,
        }
    }
}

/// A fault a debug build's reader takes at its first turn, armed at its
/// start under its own prefix of `VERBATIM_TEST_FAULT`
/// ([`verbatim_process::links::start_fault`]): `crash`, `fast-fail`, `panic` or
/// `caught-panic-crash`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum StartFault {
    /// None.
    None,
    /// An access violation on the main thread at its first turn.
    Crash,
    /// A fast fail on the main thread at its first turn, which runs no
    /// handler.
    FastFail,
    /// A panic outside a catch, on a thread of its own.
    Panic,
    /// A caught panic on the main thread, then its access violation, once the
    /// reader's copier has made its file where it is traced: one that crashes
    /// before leaves a log with no start, which is no log.
    CaughtPanicThenCrash,
}

impl StartFault {
    /// Raises it, [`Self::CaughtPanicThenCrash`] once `copied` has waited for the
    /// copier's look; [`Self::None`] raises nothing.
    pub(crate) fn raise(self, copied: impl FnOnce()) {
        match self {
            Self::None => {}
            Self::Crash => verbatim_process_record::crash::raise_access_violation(),
            Self::FastFail => std::process::abort(),
            Self::Panic => {
                // Its end ends the process.
                let _ended = std::thread::spawn(panic_on_purpose).join();
            }
            Self::CaughtPanicThenCrash => {
                copied();
                let _caught = verbatim_win32::catching::catching("start fault", panic_on_purpose);
                verbatim_process_record::crash::raise_access_violation()
            }
        }
    }
}

/// The panic of a start fault.
#[expect(clippy::panic, reason = "a test's fault is a panic")]
fn panic_on_purpose() {
    panic!("a start fault's panic")
}

/// Starts an outpost built from `commit`, answering how its workers read,
/// as `--classic-uia` says, and its link.
#[must_use]
pub fn outpost(commit: &'static str) -> (Runs, Started) {
    let (given, started) = begin::<(Inherited, OutpostLine)>(
        Taker::Outpost,
        "verbatim-outpost is started by Verbatim ({refused}). Usage:\n  \
         verbatim-outpost --pipe-in <handle> --pipe-out <handle> --generation <core>.<reader> \
         [--classic-uia] \
         [--trace <handle> [--recording-folder <folder>]]",
        commit,
        |line| Start::Outpost {
            remote_operations: line.options.remote_operations,
            windows_crash_dumps: line.windows_crash_dumps,
        },
    );
    (runs(given.options), started)
}

/// Starts the listener built from `commit`, answering the processes Core
/// ignores, whose facts it drops, and its link.
#[must_use]
pub fn listener(commit: &'static str) -> (BTreeSet<Pid>, Started) {
    let (given, started) = begin::<(Inherited, ListenerLine)>(
        Taker::Listener,
        "verbatim-listener is started by Verbatim ({refused}). Usage:\n  \
         verbatim-listener --pipe-in <handle> --pipe-out <handle> --generation <core>.<reader> \
         [--ignore-pids <pid,pid>] \
         [--trace <handle> [--recording-folder <folder>]]",
        commit,
        |line| Start::Listener {
            ignored: line.ignored.clone(),
            windows_crash_dumps: line.windows_crash_dumps,
        },
    );
    (given.ignored.into_iter().collect(), started)
}

/// A reader's line, which names the pipes and the section it inherited.
trait Piped {
    /// The rest of the line.
    type Rest: Logged + Named;

    /// What the line names to take, and the rest of it.
    fn split(self) -> (Inherited, Self::Rest);
}

impl<L: Logged + Named> Piped for (Inherited, L) {
    type Rest = L;

    fn split(self) -> (Inherited, L) {
        self
    }
}

/// A line that names its process in the log.
trait Named {
    /// The name.
    fn log_name(&self) -> ProcessName;

    /// What its traces begin with.
    fn origin(&self) -> Origin;

    /// Whether its crashes are left to Windows Error Reporting.
    fn windows_crash_dumps(&self) -> bool;
}

impl Named for OutpostLine {
    fn log_name(&self) -> ProcessName {
        self.log_name()
    }

    fn origin(&self) -> Origin {
        self.origin()
    }

    fn windows_crash_dumps(&self) -> bool {
        self.windows_crash_dumps
    }
}

impl Named for ListenerLine {
    fn log_name(&self) -> ProcessName {
        self.log_name()
    }

    fn origin(&self) -> Origin {
        self.origin()
    }

    fn windows_crash_dumps(&self) -> bool {
        self.windows_crash_dumps
    }
}

/// How an outpost's workers read ([`ReadsBy::chosen`]).
const fn runs(options: OutpostOptions) -> Runs {
    Runs::Outpost(ReadsBy::chosen(options.remote_operations))
}

/// The start both readers make, the start fault taken under `taker`'s
/// prefix: `usage`, with `{refused}` replaced by the reason, is reported for
/// a line it cannot read.
fn begin<L>(
    taker: Taker,
    usage: &str,
    commit: &'static str,
    start: impl FnOnce(&L::Rest) -> Start<Vec<u8>>,
) -> (L::Rest, Started)
where
    L: Line<Refused = verbatim_process::links::arguments::rewrite::LineRefused> + Piped,
{
    // The process's one panic hook: a panic outside a catch ends the
    // reader at once with `ReaderEnd::Panicked`.
    verbatim_process_record::panics::install(verbatim_process_record::panics::Policy::Ends);
    // The process's unhandled-exception filter: a native crash on any
    // thread ends the reader with the exception's code, which Core parses
    // as `ChildEnd::Crashed`, before Windows Error Reporting would report
    // it, once Core has snapshotted it through its crash link.
    verbatim_process_record::crash::install_exception_filter();
    let line = match starts::arguments::<L>() {
        Ok(line) => line,
        Err(refused) => {
            report_error!("{}", usage.replace("{refused}", &refused.to_string()));
            start_failed();
        }
    };
    let (
        Inherited {
            pipes,
            crash,
            recording,
        },
        line,
    ) = line.split();
    // Straight after the parse, so that a crash from here on is saved.
    let linked = crash.map_or(
        Ok(()),
        verbatim_process::links::inherited::take_inherited_link,
    );
    verbatim_win32::error_reporting::follow(line.windows_crash_dumps());
    start_log(&line.log_name());
    if let Err(miss) = linked {
        log::warning!(
            Category::Processes,
            %miss, "the crash link cannot be taken; a crash leaves no call stacks"
        );
    }
    let faults = [
        ("crash", StartFault::Crash),
        ("fast-fail", StartFault::FastFail),
        ("panic", StartFault::Panic),
        ("caught-panic-crash", StartFault::CaughtPanicThenCrash),
    ];
    let fault = match start_fault::read(taker, &faults) {
        Ok(fault) => fault.unwrap_or(StartFault::None),
        Err(refused) => {
            report_error!("the reader cannot start: {refused}");
            start_failed();
        }
    };
    if let Err(error) = verbatim_win32::clock::start() {
        report_error!("the run's clock cannot be read: {error}");
        start_failed();
    }
    let pipes = match verbatim_process::links::inherited::take_inherited_pipes(pipes) {
        Ok(pipes) => pipes,
        Err(error) => {
            report_error!("the reader cannot take its pipes: {error}");
            start_failed();
        }
    };
    let (recorder, own) = starts::start(
        &line,
        recording,
        Build {
            commit,
            profile: Build::profile(),
        },
        Starting {
            role: "reader main",
            // The main thread joins the apartment first thing in the
            // shell's start, before any call.
            apartment: Apartment::Mta,
            start: start(&line),
        },
    );
    let origin = line.origin();
    let started = Started {
        pipes,
        recorder,
        own,
        origin,
        fault,
    };
    (line, started)
}

#[cfg(test)]
mod tests {
    use verbatim_process::links::arguments::rewrite::OutpostLine;
    use verbatim_reading::platform::{ReadsBy, Runs};

    use super::runs;

    /// `--classic-uia` makes the workers read by plain calls, and its
    /// absence by remote programs.
    #[test]
    fn classic_uia_makes_the_workers_read_by_calls() {
        let mode = |classic: &[&str]| {
            let args = ["--pipe-in", "1", "--pipe-out", "2", "--generation", "1.7"];
            let args: Vec<std::ffi::OsString> = args
                .iter()
                .chain(classic)
                .map(std::ffi::OsString::from)
                .collect();
            let (_, line) = OutpostLine::parse(args).expect("a command line");
            runs(line.options)
        };
        assert_eq!(mode(&[]), Runs::Outpost(ReadsBy::Programs));
        assert_eq!(mode(&["--classic-uia"]), Runs::Outpost(ReadsBy::Calls));
    }
}
