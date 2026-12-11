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

use verbatim_model::peer::end::ReaderEnd;
use verbatim_model::peer::{Assignment, FromOutpost, Time, ToAssignedOutpost, ToUnassignedOutpost};
use verbatim_outpost_logic_rewrite::{Input, Outpost, Refused, Stage, Untaken};
use verbatim_process::arguments::OutpostOptions;
use verbatim_process::arguments::rewrite::OutpostLine;
use verbatim_process::link::{Undecoded, decode};
use verbatim_process::report_error;
use verbatim_process::transport::Parts;
use verbatim_reader_rules_rewrite::answers::{Unheld, hold_run};
use verbatim_reader_rules_rewrite::platform::{ReadsBy, Runs};
use verbatim_reader_rules_rewrite::reader::Effect;
use verbatim_reader_rules_rewrite::registration::FollowHeard;
use verbatim_reader_windows::platform::{Element, WinPlatform};
use verbatim_reader_windows::shell::{self, Root, ShellInput, Stop};
use verbatim_recording::api::{Held, Recorded};
use verbatim_recording::ids::ReaderRole;

/// The program's run, held open.
type RunHeld = Held<verbatim_live::Process>;

/// The outpost's root, as the shell steps it, which holds its program's
/// run from its `Assign` for its life, so that the run's id names no other
/// process.
struct OutpostRoot {
    outpost: Outpost<Element, RunHeld>,
}

impl OutpostRoot {
    /// Holds the run `assignment` names, through the outpost's recorded
    /// process calls, or ends the outpost before it answers anything, as
    /// [`Unheld::end`] says.
    fn hold(assignment: &Assignment) -> Result<RunHeld, Stop> {
        let mut api = Recorded::new(verbatim_live::System, verbatim_recording::recorder::get());
        hold_run(&mut api, assignment.program).map_err(|unheld| {
            if unheld != Unheld::Gone {
                tracing::warn!(?assignment, ?unheld, "the program could not be held");
            }
            Stop::Ends(unheld.end())
        })
    }
}

impl Root for OutpostRoot {
    type Sent = FromOutpost;

    fn start(&mut self) -> Vec<Effect<Element, FromOutpost>> {
        self.outpost.start()
    }

    /// Decodes a frame by whether the outpost has its program: before it
    /// only `Ping`, `Handled` and `Assign` decode, after it only requests,
    /// cancels and held views.
    fn message(
        &mut self,
        parts: Parts<'_>,
        _: Time,
        _: &mut WinPlatform,
    ) -> Result<Vec<Effect<Element, FromOutpost>>, Stop> {
        let untaken = |Untaken(stage)| {
            Stop::Undecoded(Undecoded(format!(
                "a message its {stage:?} state cannot take"
            )))
        };
        match self.outpost.stage() {
            Stage::Unassigned => {
                let message = decode::<ToUnassignedOutpost>(parts)?;
                let taken = self.outpost.unassigned(&message, Self::hold);
                taken.map_err(|refused| match refused {
                    Refused::Untaken(refused) => untaken(refused),
                    Refused::Unheld(stop) => stop,
                })
            }
            Stage::Assigned => {
                let message = decode::<ToAssignedOutpost>(parts)?;
                self.outpost.assigned(message).map_err(untaken)
            }
        }
    }

    fn step(
        &mut self,
        input: ShellInput<FromOutpost>,
        _: Time,
        _: &mut WinPlatform,
    ) -> Result<Vec<Effect<Element, FromOutpost>>, ReaderEnd> {
        let input = match input {
            // It asks for no due (`next_due`), as no caret watch waits in an
            // outpost (`docs/design/live-focus.md`, step 6), so a due is the
            // shell's defect.
            ShellInput::Due => return Err(ReaderEnd::Defect),
            ShellInput::Completed(worker, outcome, figures) => {
                Input::Completed(worker, outcome, figures)
            }
            ShellInput::Answered(registered) => Input::Registered(registered),
            ShellInput::Delivered(FollowHeard {
                number,
                window,
                heard,
            }) => Input::Heard(number, window, heard),
        };
        Ok(self.outpost.step(input))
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
    let (pipes, line) = match OutpostLine::parse(std::env::args_os().skip(1).collect()) {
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
    let pipes = unsafe { verbatim_process::inherited_pipe_handles(pipes.pipe_in, pipes.pipe_out) };
    let pipes = match pipes {
        Ok(pipes) => pipes,
        Err(error) => {
            report_error!("outpost: {error}");
            shell::start_failed();
        }
    };
    // The root and the callbacks make plain calls whatever the mode.
    let root = OutpostRoot {
        outpost: Outpost::default(),
    };
    let log = shell::ReaderLog {
        role: ReaderRole::Outpost,
        recording: line.recording,
    };
    shell::run(root, pipes, &log, Runs::Outpost(reads_by(line.options)))
}

/// How the outpost's workers read, which `uia.remote_operations` chooses
/// and Core's shell passes as the absence or presence of `--classic-uia`.
const fn reads_by(options: OutpostOptions) -> ReadsBy {
    if options.remote_operations {
        ReadsBy::Programs
    } else {
        ReadsBy::Calls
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
