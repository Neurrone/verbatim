//! The listener's root as its shell steps it, the live shell and the
//! replay alike (`verbatim_reader_rules_rewrite::shell`).

use std::collections::BTreeSet;
use std::fmt::Debug;

use verbatim_model::Pid;
use verbatim_protocol::peer::end::ReaderEnd;
use verbatim_protocol::peer::{FromListener, Time, ToListener};
use verbatim_reader_rules_rewrite::reader::Effect;
use verbatim_reader_rules_rewrite::role::ListenerAnswer;
use verbatim_reader_rules_rewrite::shell::{Root, ShellInput, Stop, decode};

use crate::{Input, Listener, StartFailed};

/// The listener's root, as the shell steps it.
#[derive(Debug)]
pub struct ListenerRoot<E: Debug> {
    listener: Listener<E>,
    /// What the listener does at its start, until the shell takes it.
    start: Vec<Effect<E, FromListener>>,
}

impl<E: Clone + Debug> ListenerRoot<E> {
    /// The listener, which ignores the processes `ignored` names, from its
    /// `Start`.
    #[must_use]
    pub fn new(ignored: BTreeSet<Pid>) -> Self {
        let (listener, start) = Listener::new(ignored);
        Self { listener, start }
    }

    /// The listener.
    #[must_use]
    pub const fn listener(&self) -> &Listener<E> {
        &self.listener
    }
}

impl<E: Clone + Debug> Root<E> for ListenerRoot<E> {
    type Sent = FromListener;

    fn start(&mut self) -> Vec<Effect<E, FromListener>> {
        std::mem::take(&mut self.start)
    }

    fn message(&mut self, body: &[u8], now: Time) -> Result<Vec<Effect<E, FromListener>>, Stop> {
        let message = decode::<ToListener>(body)?;
        let stepped = self.listener.step(Input::Core(message), now);
        stepped.map_err(|StartFailed| Stop::Ends(ReaderEnd::StartFailed))
    }

    fn step(
        &mut self,
        input: ShellInput<E, FromListener>,
        now: Time,
    ) -> Result<Vec<Effect<E, FromListener>>, ReaderEnd> {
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
