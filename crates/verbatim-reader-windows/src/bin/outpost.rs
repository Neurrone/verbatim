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

use verbatim_model::DEFECT_TARGET;
use verbatim_model::peer::end::ReaderEnd;
use verbatim_model::peer::{FromOutpost, Time, ToAssignedOutpost, ToUnassignedOutpost};
use verbatim_outpost_logic_rewrite::{Input, Outpost, Stage, Untaken};
use verbatim_process::arguments::OutpostOptions;
use verbatim_process::arguments::rewrite::OutpostLine;
use verbatim_process::child::init_tracing;
use verbatim_process::link::{Undecoded, decode};
use verbatim_process::report_error;
use verbatim_process::transport::Parts;
use verbatim_reader_rules_rewrite::reader::Effect;
use verbatim_reader_windows::events::Delivered;
use verbatim_reader_windows::platform::{CallsOnly, Element, WinPlatform};
use verbatim_reader_windows::programs::Remote;
use verbatim_reader_windows::shell::{self, Root, ShellInput, Stop};

/// The outpost's root, as the shell steps it.
struct OutpostRoot(Outpost<Element>);

impl Root for OutpostRoot {
    type Sent = FromOutpost;

    /// Decodes a frame by whether the outpost has its program: before it
    /// only `Ping`, `Handled` and `Assign` decode, after it only requests,
    /// cancels and held views.
    fn message(
        &mut self,
        parts: Parts<'_>,
        now: Time,
        _: &mut WinPlatform<CallsOnly>,
    ) -> Result<Vec<Effect<Element, FromOutpost>>, Stop> {
        let taken = match self.0.stage() {
            Stage::Unassigned => {
                let message = decode::<ToUnassignedOutpost>(parts)?;
                self.0.unassigned(&message, now)
            }
            Stage::Assigned => {
                let message = decode::<ToAssignedOutpost>(parts)?;
                self.0.assigned(message, now)
            }
        };
        taken.map_err(|Untaken(stage)| {
            Stop::Undecoded(Undecoded(format!(
                "a message its {stage:?} state cannot take"
            )))
        })
    }

    fn step(
        &mut self,
        input: ShellInput,
        now: Time,
        _: &mut WinPlatform<CallsOnly>,
    ) -> Result<Vec<Effect<Element, FromOutpost>>, ReaderEnd> {
        let input = match input {
            ShellInput::Completed(worker, outcome) => Input::Completed(worker, outcome),
            ShellInput::Delivered(Delivered::Element(number, window, heard)) => {
                Input::Heard(number, window, heard)
            }
            ShellInput::Delivered(Delivered::Destroyed(window)) => Input::Destroyed(window),
            ShellInput::Delivered(Delivered::Desktop(heard)) => {
                tracing::error!(target: DEFECT_TARGET, ?heard,
                    "an outpost heard the listener's kind of event");
                // It may hold an element, which the main thread never
                // releases: it is kept until the process ends.
                std::mem::forget(heard);
                return Ok(Vec::new());
            }
            ShellInput::Exited(process) => {
                tracing::error!(target: DEFECT_TARGET, ?process,
                    "an outpost was told of an exit it never asked for");
                return Ok(Vec::new());
            }
            ShellInput::Due => Input::Due,
        };
        Ok(self.0.step(input, now))
    }

    fn next_due(&self) -> Option<Time> {
        self.0.next_due()
    }
}

fn main() {
    shell::install_panic_hook();
    init_tracing();
    if let Err(error) = verbatim_process::clock::start() {
        report_error!("the run's clock cannot be read: {error}");
        shell::start_failed();
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((pipes, line)) = OutpostLine::parse(&args) else {
        report_error!(
            "verbatim-outpost-rewrite is started by Verbatim. Usage:\n  \
             verbatim-outpost-rewrite --pipe-in <handle> --pipe-out <handle> [--classic-uia]"
        );
        shell::start_failed();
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
            report_error!("outpost: {error}");
            shell::start_failed();
        }
    };
    // The root and the callbacks make plain calls whatever the mode.
    let root = OutpostRoot(Outpost::default());
    match Mode::of(line.options) {
        Mode::Remote => shell::run(root, pipes, None, || Remote),
        Mode::CallsOnly => shell::run(root, pipes, None, || CallsOnly),
    }
}

/// How the outpost's workers read: runs of text steps as remote programs,
/// or every step by plain calls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Remote,
    CallsOnly,
}

impl Mode {
    /// The mode `uia.remote_operations` chooses, which Core's shell passes
    /// as the absence or presence of `--classic-uia`.
    const fn of(options: OutpostOptions) -> Self {
        if options.remote_operations {
            Self::Remote
        } else {
            Self::CallsOnly
        }
    }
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
            let args: Vec<String> = args
                .iter()
                .chain(classic)
                .map(|arg| (*arg).to_owned())
                .collect();
            let (_, line) = OutpostLine::parse(&args).expect("a command line");
            Mode::of(line.options)
        };
        assert_eq!(mode(&[]), Mode::Remote);
        assert_eq!(mode(&["--classic-uia"]), Mode::CallsOnly);
    }
}
