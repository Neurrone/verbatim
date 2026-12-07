//! `verbatim-outpost-rewrite.exe`: the rewrite's outpost, its root
//! (`verbatim_outpost_logic_rewrite::Outpost`) served by the reader shell
//! over Core's pipes (`books/dev/src/reference/crates/verbatim-reader-windows.md`).
//!
//! Started with `--pipe-in <handle> --pipe-out <handle>`, then
//! `--target-pid <pid>` or `--spare <launch>`
//! (`verbatim_process::arguments::OutpostArguments`), both handles
//! overlapped pipe ends it inherited. An outpost of an application hooks
//! its windows' destruction; a spare hooks nothing.

use std::process::ExitCode;

use verbatim_model::DEFECT_TARGET;
use verbatim_model::peer::Time;
use verbatim_outpost_logic_rewrite::{Input, Outpost};
use verbatim_process::arguments::{OutpostArguments, OutpostTarget};
use verbatim_process::child::init_tracing;
use verbatim_process::report_error;
use verbatim_reader_rules_rewrite::reader::Effect;
use verbatim_reader_windows::events::{Delivered, Hooked};
use verbatim_reader_windows::platform::{CallsOnly, Element, WinPlatform};
use verbatim_reader_windows::programs::Remote;
use verbatim_reader_windows::shell::{self, Root, ShellInput};

/// The outpost's root, as the shell steps it.
struct OutpostRoot(Outpost<Element>);

impl Root for OutpostRoot {
    fn step(
        &mut self,
        input: ShellInput,
        now: Time,
        _: &mut WinPlatform<CallsOnly>,
    ) -> Vec<Effect<Element>> {
        let input = match input {
            ShellInput::Core(message) => Input::Core(message),
            ShellInput::Completed(worker, outcome) => Input::Completed(worker, outcome),
            ShellInput::Delivered(Delivered::Element(number, window, heard)) => {
                Input::Heard(number, window, heard)
            }
            ShellInput::Delivered(Delivered::Destroyed(window)) => Input::Destroyed(window),
            ShellInput::Delivered(Delivered::Desktop(heard)) => {
                tracing::error!(target: DEFECT_TARGET, ?heard,
                    "an outpost heard the listener's kind of event");
                // It may hold an element, which the root thread never
                // releases: it is kept until the process ends.
                std::mem::forget(heard);
                return Vec::new();
            }
            ShellInput::Exited(process) => {
                tracing::error!(target: DEFECT_TARGET, ?process,
                    "an outpost was told of an exit it never asked for");
                return Vec::new();
            }
            ShellInput::Due => Input::Due,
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
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some((pipes, arguments)) = OutpostArguments::parse(&args) else {
        report_error!(
            "verbatim-outpost-rewrite is started by Verbatim. Usage:\n  \
             verbatim-outpost-rewrite --pipe-in <handle> --pipe-out <handle> (--target-pid <pid> | --spare <launch>)"
        );
        return ExitCode::FAILURE;
    };
    // SAFETY: the values of the overlapped pipe ends this process
    // inherited and uses nowhere else; `inherited_pipe_handles` checks that
    // they are distinct open pipes, so a malformed command line fails here.
    let pipes = unsafe { verbatim_process::inherited_pipe_handles(pipes.pipe_in, pipes.pipe_out) };
    let pipes = match pipes {
        Ok(pipes) => pipes,
        Err(error) => {
            report_error!("outpost: {error}");
            return ExitCode::from(2);
        }
    };
    let hooked = match arguments.target {
        OutpostTarget::Application(pid) => Some(Hooked::Outpost(pid)),
        OutpostTarget::Spare(_) => None,
    };
    // Its workers run runs of text steps as remote programs; the root and
    // the callbacks make plain calls.
    shell::run(OutpostRoot(Outpost::default()), pipes, hooked, || Remote)
}
