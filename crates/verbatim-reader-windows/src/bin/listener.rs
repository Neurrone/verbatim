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
use verbatim_model::peer::end::ReaderEnd;
use verbatim_model::peer::{FromListener, Time, ToListener};
use verbatim_process::arguments::rewrite::ListenerLine;
use verbatim_process::link::decode;
use verbatim_process::report_error;
use verbatim_process::transport::Parts;
use verbatim_reader_rules_rewrite::platform::Runs;
use verbatim_reader_rules_rewrite::reader::Effect;
use verbatim_reader_rules_rewrite::role::ListenerAnswer;
use verbatim_reader_windows::platform::{Element, WinPlatform};
use verbatim_reader_windows::shell::{self, Root, ShellInput, Stop};
use verbatim_recording::ids::ReaderRole;
use verbatim_recording::raw::Raw;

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
        _: &mut WinPlatform,
    ) -> Result<Vec<Effect<Element, FromListener>>, Stop> {
        let message = decode::<ToListener>(parts)?;
        let stepped = self.listener.step(Input::Core(message), now);
        stepped.map_err(|StartFailed| Stop::Ends(ReaderEnd::StartFailed))
    }

    fn step(
        &mut self,
        input: ShellInput<FromListener>,
        now: Time,
        _: &mut WinPlatform,
    ) -> Result<Vec<Effect<Element, FromListener>>, ReaderEnd> {
        let input = match input {
            // It asks for no due (`next_due`), as a foreground's events pass
            // at once (`docs/design/live-focus.md`, step 4), so a due is the
            // shell's defect.
            ShellInput::Due => return Err(ReaderEnd::Defect),
            ShellInput::Completed(worker, outcome, figures) => {
                Input::Completed(worker, outcome, figures)
            }
            ShellInput::Answered(ListenerAnswer::Registered(made)) => Input::Registered(made),
            ShellInput::Answered(ListenerAnswer::Exited(process)) => Input::Exited(process),
            ShellInput::Answered(ListenerAnswer::Unopenable(run)) => Input::Unopenable(run),
            ShellInput::Delivered(heard) => Input::Heard(heard),
        };
        // Only the desktop's registration, made at its start, fails it.
        self.listener
            .step(input, now)
            .map_err(|StartFailed| ReaderEnd::StartFailed)
    }

    fn next_due(&self) -> Option<Time> {
        None
    }
}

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
    let ignored = line.ignored;
    let make = move || {
        // The processes Core ignores, from the command line: an input of
        // the listener's reducer, recorded as a call (`docs/design/recording.md`,
        // section 3.1).
        let ignored = verbatim_recording::recorder::get().call(
            "ignored processes",
            Vec::new,
            || ignored,
            |pids| Raw::List(pids.iter().map(|pid| Raw::Uint(u64::from(pid.0))).collect()),
        );
        let (listener, start) = Listener::new(ignored.into_iter().collect());
        ListenerRoot { listener, start }
    };
    let log = shell::ReaderLog {
        role: ReaderRole::Listener,
        recording: line.recording,
    };
    shell::run_listener(make, pipes, &log, Runs::Listener)
}
