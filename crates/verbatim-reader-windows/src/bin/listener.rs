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

use verbatim_listener_logic_rewrite::{Input, Listener, StartFailed};
use verbatim_model::DEFECT_TARGET;
use verbatim_model::peer::end::ReaderEnd;
use verbatim_model::peer::{FromListener, Time, ToListener};
use verbatim_process::arguments::rewrite::ListenerLine;
use verbatim_process::child::init_tracing;
use verbatim_process::link::decode;
use verbatim_process::report_error;
use verbatim_process::transport::Parts;
use verbatim_reader_rules_rewrite::event::Front;
use verbatim_reader_rules_rewrite::reader::Effect;
use verbatim_reader_windows::events::{Delivered, Hooked};
use verbatim_reader_windows::platform::{CallsOnly, Element, WinPlatform};
use verbatim_reader_windows::shell::{self, Root, ShellInput, Stop};

/// The listener's root, as the shell steps it.
struct ListenerRoot {
    listener: Listener<Element>,
    /// What the listener does at its start, until the shell takes it.
    start: Vec<Effect<Element, FromListener>>,
}

impl Root for ListenerRoot {
    type Sent = FromListener;

    fn start(&mut self) -> Vec<Effect<Element, FromListener>> {
        std::mem::take(&mut self.start)
    }

    fn message(
        &mut self,
        parts: Parts<'_>,
        now: Time,
        _: &mut WinPlatform<CallsOnly>,
    ) -> Result<Vec<Effect<Element, FromListener>>, Stop> {
        let message = decode::<ToListener>(parts)?;
        let stepped = self.listener.step(Input::Core(message), now);
        stepped.map_err(|StartFailed| Stop::Ends(ReaderEnd::StartFailed))
    }

    fn step(
        &mut self,
        input: ShellInput,
        now: Time,
        platform: &mut WinPlatform<CallsOnly>,
    ) -> Result<Vec<Effect<Element, FromListener>>, ReaderEnd> {
        let input = match input {
            ShellInput::Completed(worker, outcome) => Input::Completed(worker, outcome),
            ShellInput::Registered(registered) => Input::Registered(registered),
            ShellInput::Delivered(Delivered::Desktop(heard)) => Input::Heard(heard),
            ShellInput::Delivered(other) => {
                tracing::error!(target: DEFECT_TARGET, ?other,
                    "the listener heard an outpost's kind of event");
                // It may hold an element, which the main thread never
                // releases: it is kept until the process ends.
                std::mem::forget(other);
                return Ok(Vec::new());
            }
            ShellInput::Exited(process) => Input::Exited(process),
            ShellInput::Due => Input::Due(Front::read(platform)),
        };
        // Only the desktop's registration, made at its start, fails it.
        self.listener
            .step(input, now)
            .map_err(|StartFailed| ReaderEnd::StartFailed)
    }

    fn next_due(&self) -> Option<Time> {
        self.listener.next_due()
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
    let Some((pipes, line)) = ListenerLine::parse(&args) else {
        report_error!(
            "verbatim-listener-rewrite is started by Verbatim. Usage:\n  \
             verbatim-listener-rewrite --pipe-in <handle> --pipe-out <handle> [--ignore-pids <pid,pid>]"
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
            report_error!("listener: {error}");
            shell::start_failed();
        }
    };
    let (listener, start) = Listener::new(line.ignored.into_iter().collect());
    let root = ListenerRoot { listener, start };
    shell::run(root, pipes, Some(Hooked::Listener), || CallsOnly)
}
