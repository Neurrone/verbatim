//! `verbatim-outpost-rewrite.exe`: the rewrite's outpost, its root
//! (`verbatim_outpost_logic_rewrite::Outpost`) served by the reader shell
//! over Core's pipes (`books/dev/src/reference/crates/verbatim-reader-windows.md`).
//!
//! Started with `--pipe-in <handle> --pipe-out <handle>`, and
//! `--classic-uia` when its workers read by plain calls rather than remote
//! programs (`verbatim_process::arguments::rewrite::OutpostLine`), both
//! handles overlapped pipe ends it inherited. It starts with no program and
//! hooks nothing (`docs/design/protocol.md`, changes 2 and 8).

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

use verbatim_live::Live;
use verbatim_outpost_logic_rewrite::root::OutpostRoot;
use verbatim_process::arguments::OutpostOptions;
use verbatim_process::arguments::Pipes;
use verbatim_process::arguments::rewrite::OutpostLine;
use verbatim_process::recording::start::{Build, Starting};
use verbatim_process::report_error;
use verbatim_reader_rules_rewrite::platform::{ReadsBy, Runs};
use verbatim_reader_windows::platform::Element;
use verbatim_reader_windows::shell;
use verbatim_recording::api::Recorded;
use verbatim_recording::line::Apartment;
use verbatim_recording::start::Start;

fn main() {
    shell::install_panic_hook();
    shell::start_log();
    if let Err(error) = verbatim_process::clock::start() {
        report_error!("the run's clock cannot be read: {error}");
        shell::start_failed();
    }
    let parsed = match Live::arguments::<(Pipes, OutpostLine)>() {
        Ok(parsed) => parsed,
        Err(refused) => {
            report_error!(
                "verbatim-outpost-rewrite is started by Verbatim ({refused}). Usage:\n  \
                 verbatim-outpost-rewrite --pipe-in <handle> --pipe-out <handle> [--classic-uia] \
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
            report_error!("outpost: {error}");
            shell::start_failed();
        }
    };
    // The root and the callbacks make plain calls whatever the mode. The
    // root holds its program's run through the recorded process calls.
    let make = |recorder: &'static verbatim_recording::recorder::Recorder| {
        let api = Recorded::new(verbatim_live::System, recorder);
        OutpostRoot::<Element, _>::new(api)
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
            start: Start::Outpost {
                remote_operations: parsed.1.options.remote_operations,
            },
        },
    );
    shell::run(
        make,
        pipes,
        recorder,
        Runs::Outpost(reads_by(parsed.1.options)),
    )
}

/// How the outpost's workers read ([`ReadsBy::chosen`]).
const fn reads_by(options: OutpostOptions) -> ReadsBy {
    ReadsBy::chosen(options.remote_operations)
}

#[cfg(test)]
mod tests {
    use super::*;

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
            reads_by(line.options)
        };
        assert_eq!(mode(&[]), ReadsBy::Programs);
        assert_eq!(mode(&["--classic-uia"]), ReadsBy::Calls);
    }
}
