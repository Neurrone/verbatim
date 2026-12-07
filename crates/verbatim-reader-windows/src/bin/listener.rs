//! `verbatim-listener-rewrite.exe`: the rewrite's focus listener, its root
//! (`verbatim_listener_logic_rewrite::Listener`) served by the reader shell
//! over Core's pipes (`books/dev/src/reference/crates/verbatim-reader-windows.md`).
//!
//! Started with `--listener --pipe-in <handle> --pipe-out <handle>
//! --generation <n> [--ignore-pids <pid,pid>]`
//! (`verbatim_process::arguments::ListenerArguments`), both handles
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

use std::process::ExitCode;

use verbatim_listener_logic_rewrite::{Input, Listener};
use verbatim_model::DEFECT_TARGET;
use verbatim_model::peer::Time;
use verbatim_process::arguments::ListenerArguments;
use verbatim_process::child::init_tracing;
use verbatim_process::report_error;
use verbatim_reader_rules_rewrite::event::Front;
use verbatim_reader_rules_rewrite::reader::Effect;
use verbatim_reader_windows::events::{Delivered, Hooked};
use verbatim_reader_windows::platform::{CallsOnly, Element, WinPlatform};
use verbatim_reader_windows::shell::{self, Root, ShellInput};

/// The listener's root, as the shell steps it.
struct ListenerRoot(Listener<Element>);

impl Root for ListenerRoot {
    fn step(
        &mut self,
        input: ShellInput,
        now: Time,
        platform: &mut WinPlatform<CallsOnly>,
    ) -> Vec<Effect<Element>> {
        let input = match input {
            ShellInput::Core(message) => Input::Core(message),
            ShellInput::Completed(worker, outcome) => Input::Completed(worker, outcome),
            ShellInput::Delivered(Delivered::Desktop(heard)) => Input::Heard(heard),
            ShellInput::Delivered(other) => {
                tracing::error!(target: DEFECT_TARGET, ?other,
                    "the listener heard an outpost's kind of event");
                // It may hold an element, which the root thread never
                // releases: it is kept until the process ends.
                std::mem::forget(other);
                return Vec::new();
            }
            ShellInput::Exited(process) => Input::Exited(process),
            ShellInput::Due => Input::Due(Front::read(platform)),
        };
        self.0.step(input, now)
    }

    fn next_due(&self) -> Option<Time> {
        self.0.next_due()
    }
}

fn main() -> ExitCode {
    init_tracing();
    shell::install_panic_hook();
    if let Err(error) = verbatim_process::clock::start() {
        report_error!("the run's clock cannot be read: {error}");
        return ExitCode::FAILURE;
    }
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((pipes, _arguments)) = ListenerArguments::parse(&args) else {
        report_error!(
            "verbatim-listener-rewrite is started by Verbatim. Usage:\n  \
             verbatim-listener-rewrite --listener --pipe-in <handle> --pipe-out <handle> --generation <n> [--ignore-pids <pid,pid>]"
        );
        return ExitCode::FAILURE;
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
            return ExitCode::from(2);
        }
    };
    let root = ListenerRoot(Listener::default());
    shell::run(root, pipes, Some(Hooked::Listener), || CallsOnly)
}
