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
use verbatim_reader_rules_rewrite::saved::{
    self, Element, NotQuiet, Quiet, Quiets, Saved, Unrestorable,
};
use verbatim_reader_rules_rewrite::shell::{
    Root, ShellInput, Stepped, Stop, Undecoded, decode, message_time, timed,
};
use verbatim_windows_calls::api::{ProcessApi, Turn, Turns, Witnessed};

use crate::{Input, Outpost, Refused, Stage, Untaken};

/// The outpost's root, as the shell steps it, its program's run held
/// through `A`'s process calls. Its part holds the outpost, its run as its
/// recording id; it is saved only by its [`Saves`](saved::Saves), with its
/// own quiet token, and its API is supplied by the restore. Neither it
/// nor its outpost has a `Serialize` of its own:
///
/// ```compile_fail,E0277
/// use verbatim_outpost_logic_rewrite::root::OutpostRoot;
/// use verbatim_windows_calls::api::ProcessApi;
///
/// fn saved<A: ProcessApi>(root: &OutpostRoot<u64, A>) -> String {
///     serde_json::to_string(root.outpost()).unwrap()
/// }
/// ```
#[derive(Debug)]
pub struct OutpostRoot<E: Debug, A: ProcessApi> {
    outpost: Outpost<E, A::Process>,
    api: A,
}

impl<E: Clone + Debug, A: ProcessApi> OutpostRoot<E, A> {
    /// The outpost, before its assignment, holding its run through `api`.
    #[must_use]
    pub fn new(api: A) -> Self
    where
        A: Witnessed,
    {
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

    /// The root its part `saved` holds, over `api`, its elements on their
    /// way straying to `stray`, the replay's platform's.
    ///
    /// # Errors
    ///
    /// [`Unrestorable`] when `saved` is not an outpost's part.
    pub fn restore(saved: &Saved, api: A, stray: fn(E)) -> Result<Self, Unrestorable>
    where
        E: Element,
        A: Witnessed,
        A::Process: serde::de::DeserializeOwned,
    {
        let outpost = saved::restore(saved, stray, |deserializer| {
            Outpost::deserialize(deserializer)
        })?;
        Ok(Self { outpost, api })
    }
}

/// Holds the run `assignment` names through `api`, or ends the outpost
/// before it answers anything, as [`Unheld::stop`] says. Its log then names
/// the program, by its executable too: a name Windows does not give is said
/// to be unread, and ends nothing.
fn hold<A: ProcessApi + Witnessed>(
    api: &mut A,
    assignment: &Assignment,
) -> Result<A::Process, Stop> {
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
        unheld.stop()
    })?;
    let exe = held_exe(api, &held).map_err(Stop::Unread)?;
    log::read_by_harness!(
        %exe,
        pid = program.pid.get(),
        created = program.created,
        "{}",
        log::ASSIGNED
    );
    Ok(held)
}

/// Its part: the outpost's state with its outbox's data, each element and
/// its program's run as its recording id.
impl<E, A> Quiets for OutpostRoot<E, A>
where
    E: Clone + Debug + serde::Serialize,
    A: ProcessApi<Process: serde::Serialize>,
{
    /// Given only when no post holds a job.
    fn quiet(&self) -> Result<Quiet<'_>, NotQuiet> {
        self.outpost.quiet()
    }

    fn write<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        Outpost::serialize(&self.outpost, serializer)
    }
}

impl<E: Clone + Debug, A: ProcessApi + Witnessed> Root<E> for OutpostRoot<E, A> {
    type Sent = FromOutpost;

    fn start(&mut self) -> Vec<Effect<E, FromOutpost>> {
        self.outpost.start()
    }

    /// Decodes a frame by whether the outpost has its program: before it
    /// only `Ping`, `Handled` and `Assign` decode, after it only requests,
    /// cancels and held views.
    fn message<T: Turns>(
        &mut self,
        body: &[u8],
        turn: &mut Turn<'_, T>,
    ) -> Result<Vec<Effect<E, FromOutpost>>, Stop> {
        message_time(turn)?;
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

    fn step<T: Turns>(
        &mut self,
        input: ShellInput<E, FromOutpost>,
        turn: &mut Turn<'_, T>,
    ) -> Stepped<E, FromOutpost> {
        let (input, _) = timed(input, turn)?;
        let input = match input {
            // It asks for no due (`next_due`), as no caret watch waits in an
            // outpost, so a due is the shell's defect.
            ShellInput::Due => return Err(ReaderEnd::Defect.into()),
            ShellInput::Completed(worker, outcome, figures) => {
                Input::Completed(worker, *outcome, figures)
            }
            ShellInput::Panicked(worker) => Input::Panicked(worker),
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
