//! A reader's start, first thing in its binary's `main`, before any thread
//! but its log's writer (`docs/design/recording.md`, "Choosing recording at
//! start"): the panic hook, the log, the run's clock, the command line read
//! once, the pipes it inherited taken, and the recorder started with the
//! reader's `Start` in its `process` line. A start that fails is logged and
//! ends the process as `StartFailed`.

use std::collections::BTreeSet;
use std::os::windows::io::OwnedHandle;

use verbatim_model::Pid;
use verbatim_process::arguments::rewrite::{ListenerLine, OutpostLine};
use verbatim_process::arguments::{OutpostOptions, Pipes};
use verbatim_process::recording::start::{Build, Starting};
use verbatim_process::report_error;
use verbatim_reader_rules_rewrite::platform::{ReadsBy, Runs};
use verbatim_recording::line::Apartment;
use verbatim_recording::recorder::Recorder;
use verbatim_recording::start::Start;

use super::shell::{install_panic_hook, start_failed, start_log};
use crate::{Line, Live};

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
}

/// Starts an outpost built from `commit`, answering how its workers read,
/// as `--classic-uia` says, and its link.
#[must_use]
pub fn outpost(commit: &'static str) -> (Runs, Started) {
    let (given, started) = begin::<(Pipes, OutpostLine)>(
        "verbatim-outpost-rewrite is started by Verbatim ({refused}). Usage:\n  \
         verbatim-outpost-rewrite --pipe-in <handle> --pipe-out <handle> [--classic-uia] \
         [--recording-folder <folder> --recording-generation <n> --recording-peer <n>]",
        commit,
        |(_, line)| Start::Outpost {
            remote_operations: line.options.remote_operations,
        },
    );
    (runs(given.1.options), started)
}

/// Starts the listener built from `commit`, answering the processes Core
/// ignores, whose facts it drops, and its link.
#[must_use]
pub fn listener(commit: &'static str) -> (BTreeSet<Pid>, Started) {
    let (given, started) = begin::<(Pipes, ListenerLine)>(
        "verbatim-listener-rewrite is started by Verbatim ({refused}). Usage:\n  \
         verbatim-listener-rewrite --pipe-in <handle> --pipe-out <handle> [--ignore-pids <pid,pid>] \
         [--recording-folder <folder> --recording-generation <n> --recording-peer <n>]",
        commit,
        |(_, line)| Start::Listener {
            ignored: line.ignored.iter().map(|pid| pid.0).collect(),
        },
    );
    (given.1.ignored.into_iter().collect(), started)
}

/// A reader's line, which names the pipes it inherited.
trait Piped {
    /// The pipes' handle values.
    fn pipes(&self) -> &Pipes;
}

impl<L> Piped for (Pipes, L) {
    fn pipes(&self) -> &Pipes {
        &self.0
    }
}

/// How an outpost's workers read ([`ReadsBy::chosen`]).
const fn runs(options: OutpostOptions) -> Runs {
    Runs::Outpost(ReadsBy::chosen(options.remote_operations))
}

/// The start both readers make: `usage`, with `{refused}` replaced by the
/// reason, is reported for a line it cannot read.
fn begin<L>(
    usage: &str,
    commit: &'static str,
    start: impl FnOnce(&L) -> Start<Vec<u8>>,
) -> (L, Started)
where
    L: Line<Refused = verbatim_process::arguments::rewrite::LineRefused> + Piped,
{
    install_panic_hook();
    start_log();
    if let Err(error) = verbatim_process::clock::start() {
        report_error!("the run's clock cannot be read: {error}");
        start_failed();
    }
    let line = match Live::arguments::<L>() {
        Ok(line) => line,
        Err(refused) => {
            report_error!("{}", usage.replace("{refused}", &refused.to_string()));
            start_failed();
        }
    };
    let pipes = line.pipes();
    #[expect(
        unsafe_code,
        reason = "taking ownership of inherited handles cannot be checked"
    )]
    // SAFETY: the values of the overlapped pipe ends this process
    // inherited and uses nowhere else; `inherited_pipe_handles` checks that
    // they are distinct open pipes, so a malformed command line fails here.
    let pipes = unsafe { verbatim_process::inherited_pipe_handles(pipes.pipe_in, pipes.pipe_out) };
    let pipes = match pipes {
        Ok(pipes) => pipes,
        Err(error) => {
            report_error!("the reader cannot take its pipes: {error}");
            start_failed();
        }
    };
    let recorder = Live::start(
        &line,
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
    (line, Started { pipes, recorder })
}

#[cfg(test)]
mod tests {
    use verbatim_process::arguments::rewrite::OutpostLine;
    use verbatim_reader_rules_rewrite::platform::{ReadsBy, Runs};

    use super::runs;

    /// `--classic-uia` makes the workers read by plain calls, and its
    /// absence by remote programs.
    #[test]
    fn classic_uia_makes_the_workers_read_by_calls() {
        let mode = |classic: &[&str]| {
            let args = ["--pipe-in", "1", "--pipe-out", "2"];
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
