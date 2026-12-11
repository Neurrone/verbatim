//! `verbatim-listener-rewrite.exe`: the rewrite's focus listener, its root
//! (`verbatim_listener_logic_rewrite::Listener`) served by the reader shell
//! over Core's pipes (`books/dev/src/reference/crates/verbatim-reader-windows.md`).
//!
//! Started with `--pipe-in <handle> --pipe-out <handle>
//! [--ignore-pids <pid,pid>]`
//! (`verbatim_process::arguments::rewrite::ListenerLine`), both handles
//! overlapped pipe ends it inherited.

// Unit tests may panic, index, cast and compute freely
// (`docs/design/lints-and-unsafe.md`, section 1).
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::exit,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::panic_in_result_fn,
        clippy::string_slice,
        clippy::unreachable,
        clippy::unwrap_in_result,
        clippy::unwrap_used
    )
)]

use verbatim_listener_logic_rewrite::root::ListenerRoot;
use verbatim_process::arguments::rewrite::ListenerLine;
use verbatim_process::report_error;
use verbatim_reader_rules_rewrite::platform::Runs;
use verbatim_reader_windows::platform::Element;
use verbatim_reader_windows::shell;
use verbatim_recording::ids::ReaderRole;
use verbatim_recording::start::Start;

fn main() {
    shell::install_panic_hook();
    shell::start_log();
    if let Err(error) = verbatim_process::clock::start() {
        report_error!("the run's clock cannot be read: {error}");
        shell::start_failed();
    }
    let (pipes, line) = match ListenerLine::parse(std::env::args_os().skip(1).collect()) {
        Ok(parsed) => parsed,
        Err(refused) => {
            report_error!(
                "verbatim-listener-rewrite is started by Verbatim ({refused}). Usage:\n  \
                 verbatim-listener-rewrite --pipe-in <handle> --pipe-out <handle> [--ignore-pids <pid,pid>] \
                 [--recording-folder <folder> --recording-generation <n> --recording-peer <n>]"
            );
            shell::start_failed();
        }
    };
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
            report_error!("listener: {error}");
            shell::start_failed();
        }
    };
    let start = Start::Listener {
        ignored: line.ignored.iter().map(|pid| pid.0).collect(),
    };
    let ignored = line.ignored;
    let make = move |_recorder| {
        // The processes Core ignores, from the command line, which the
        // listener's `Start` holds (`docs/design/recording.md`, "Inputs that
        // do not come through an API today").
        ListenerRoot::<Element>::new(ignored.into_iter().collect())
    };
    let log = shell::ReaderLog {
        role: ReaderRole::Listener,
        recording: line.recording,
        start,
    };
    shell::run_listener(make, pipes, &log, Runs::Listener)
}
