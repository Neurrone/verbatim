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
use verbatim_live::Live;
use verbatim_process::arguments::Pipes;
use verbatim_process::arguments::rewrite::ListenerLine;
use verbatim_process::recording::start::{Build, Starting};
use verbatim_process::report_error;
use verbatim_reader_rules_rewrite::platform::Runs;
use verbatim_reader_windows::platform::Element;
use verbatim_reader_windows::shell;
use verbatim_recording::line::Apartment;
use verbatim_recording::start::Start;

fn main() {
    shell::install_panic_hook();
    shell::start_log();
    if let Err(error) = verbatim_process::clock::start() {
        report_error!("the run's clock cannot be read: {error}");
        shell::start_failed();
    }
    let parsed = match Live::arguments::<(Pipes, ListenerLine)>() {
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
    let pipes =
        unsafe { verbatim_process::inherited_pipe_handles(parsed.0.pipe_in, parsed.0.pipe_out) };
    let pipes = match pipes {
        Ok(pipes) => pipes,
        Err(error) => {
            report_error!("listener: {error}");
            shell::start_failed();
        }
    };
    let start = Start::Listener {
        ignored: parsed.1.ignored.iter().map(|pid| pid.0).collect(),
    };
    let ignored = parsed.1.ignored.clone();
    let make = move |_recorder| {
        // The processes Core ignores, from the command line, which the
        // listener's `Start` holds (`docs/design/recording.md`, "Inputs that
        // do not come through an API today").
        ListenerRoot::<Element>::new(ignored.into_iter().collect())
    };
    let recorder = Live::start(
        &parsed,
        Build {
            commit: env!("VERBATIM_COMMIT"),
            profile: Build::profile(),
        },
        Starting {
            role: "reader main",
            // The main thread joins the apartment first thing in the
            // shell's start, before any call.
            apartment: Apartment::Mta,
            start,
        },
    );
    shell::run_listener(make, pipes, recorder, Runs::Listener)
}
