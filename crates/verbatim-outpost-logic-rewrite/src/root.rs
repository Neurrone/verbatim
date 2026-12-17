//! The outpost's root as its shell steps it, the live shell and the replay
//! alike (`verbatim_reader_rules_rewrite::shell`): it holds its program's
//! run from its `Assign` for its life, through its process calls, so that
//! the run's id names no other process.

use std::fmt::Debug;

use verbatim_log::{self as log, Category};
use verbatim_protocol::peer::end::ReaderEnd;
use verbatim_protocol::peer::{
    Assignment, FromOutpost, Time, ToAssignedOutpost, ToUnassignedOutpost,
};
use verbatim_reader_rules_rewrite::answers::{Unheld, held_exe, hold_run};
use verbatim_reader_rules_rewrite::reader::Effect;
use verbatim_reader_rules_rewrite::registration::FollowHeard;
use verbatim_reader_rules_rewrite::shell::{Root, ShellInput, Stop, Undecoded, decode};
use verbatim_windows_calls::api::ProcessApi;

use crate::{Input, Outpost, Refused, Stage, Untaken};

/// The outpost's root, as the shell steps it, its program's run held
/// through `A`'s process calls.
#[derive(Debug)]
pub struct OutpostRoot<E: Debug, A: ProcessApi> {
    outpost: Outpost<E, A::Process>,
    api: A,
}

impl<E: Clone + Debug, A: ProcessApi> OutpostRoot<E, A> {
    /// The outpost, before its assignment, holding its run through `api`.
    #[must_use]
    pub fn new(api: A) -> Self {
        Self {
            outpost: Outpost::default(),
            api,
        }
    }

    /// The outpost.
    #[must_use]
    pub const fn outpost(&self) -> &Outpost<E, A::Process> {
        &self.outpost
    }
}

/// Holds the run `assignment` names through `api`, or ends the outpost
/// before it answers anything, as [`Unheld::end`] says. Its log then names
/// the program, by its executable too: a name Windows does not give is said
/// to be unread, and ends nothing.
fn hold<A: ProcessApi>(api: &mut A, assignment: &Assignment) -> Result<A::Process, Stop> {
    let program = assignment.program;
    let held = hold_run(api, program).map_err(|unheld| {
        if unheld != Unheld::Gone {
            log::handled!(
                Category::Processes,
                ?assignment,
                ?unheld,
                "the program could not be held"
            );
        }
        Stop::Ends(unheld.end())
    })?;
    let exe = held_exe(api, &held).map_err(|unheld| Stop::Ends(unheld.end()))?;
    log::info!(
        Category::Processes,
        %exe,
        pid = program.pid.get(),
        created = program.created,
        "{}",
        log::ASSIGNED
    );
    Ok(held)
}

impl<E: Clone + Debug, A: ProcessApi> Root<E> for OutpostRoot<E, A> {
    type Sent = FromOutpost;

    fn start(&mut self) -> Vec<Effect<E, FromOutpost>> {
        self.outpost.start()
    }

    /// Decodes a frame by whether the outpost has its program: before it
    /// only `Ping`, `Handled` and `Assign` decode, after it only requests,
    /// cancels and held views.
    fn message(&mut self, body: &[u8], _: Time) -> Result<Vec<Effect<E, FromOutpost>>, Stop> {
        let untaken = |Untaken(stage)| {
            Stop::Undecoded(Undecoded(format!(
                "a message its {stage:?} state cannot take"
            )))
        };
        match self.outpost.stage() {
            Stage::Unassigned => {
                let message = decode::<ToUnassignedOutpost>(body)?;
                let api = &mut self.api;
                let taken = self
                    .outpost
                    .unassigned(&message, |assignment| hold(api, assignment));
                taken.map_err(|refused| match refused {
                    Refused::Untaken(refused) => untaken(refused),
                    Refused::Unheld(stop) => stop,
                })
            }
            Stage::Assigned => {
                let message = decode::<ToAssignedOutpost>(body)?;
                self.outpost.assigned(message).map_err(untaken)
            }
        }
    }

    fn step(
        &mut self,
        input: ShellInput<E, FromOutpost>,
        _: Time,
    ) -> Result<Vec<Effect<E, FromOutpost>>, ReaderEnd> {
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
