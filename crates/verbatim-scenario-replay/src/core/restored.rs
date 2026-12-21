//! Core restored in the replay (`docs/design/trace.md`, "Start points and
//! the one rule"): from its root part, the reducer through
//! `Reducer::restore` and the shell's facts the part holds, by recording
//! id; and the checkpoint check, which at each quiet turn restores Core
//! from its own saved form and goes on with it.

use std::num::NonZeroU32;
use std::sync::Arc;

use verbatim_core_rewrite::{Answered, Idleness, Reducer, Restoring, Saved, Unrestorable};
use verbatim_core_shell_logic::checkpoint::{Pipe, RootRead};
use verbatim_core_shell_logic::serve::Steps as _;
use verbatim_protocol::peer::RequestNumber;
use verbatim_recording::line::{Checkpoint, Kind, Part};
use verbatim_windows_calls::object::ObjectId;

use super::{Check, Core, Replaying, State, Woke, stray};

impl Core {
    /// Restores Core from its root part, its thread's line at `place`, as
    /// its start point: the reducer, its pending launches' tickets, and
    /// the shell's facts. Its thread's turns go on from there.
    pub(super) fn restore_at(&mut self, place: usize) {
        let Some(Kind::Checkpoint(Checkpoint {
            part: Part::Root { state, .. },
            ..
        })) = self.shell.line(place)
        else {
            self.shell
                .miss(format_args!("no root part of Core's at place {place}"));
            self.state = State::Unrestored;
            return;
        };
        let read = match serde_json::from_str::<RootRead<'_, ObjectId>>(state.text()) {
            Ok(read) => read,
            Err(error) => {
                self.shell
                    .miss(format_args!("Core's root part does not read back: {error}"));
                self.state = State::Unrestored;
                return;
            }
        };
        let saved = read.saved();
        let shell = &mut self.shell;
        for child in read.shell.children {
            shell.children.insert(child.generation, child.log);
            if child.closed {
                shell.closed.insert(child.log);
            }
            match child.pipe {
                // The place written last, the one before the next.
                Pipe::Writing { next } => {
                    if let Some(last) = NonZeroU32::new(next.get().saturating_sub(1)) {
                        shell.places.insert(child.generation, last);
                    }
                }
                Pipe::Broken => {
                    shell.broken.insert(child.generation);
                }
            }
        }
        shell.ignored = read.shell.ignored;
        shell.world.borrow_mut().start_at(place);
        shell.begin(self.thread, place);
        self.state = match self.shell.restored(&saved) {
            Ok(reducer) => State::Running(Box::new(reducer)),
            Err(error) => {
                self.shell.miss(error);
                State::Unrestored
            }
        };
    }

    /// The checkpoint check: at a quiet turn, Core is restored from its
    /// own saved form and goes on with it. The replaced reducer and its
    /// launches' tickets are forgotten, a test's leak, so that none of
    /// their tokens answers. Each restore is counted
    /// ([`Self::restored`]), so that a check shows it restored at all.
    pub(super) fn restore_quiet(&mut self) {
        let Some(count) = self.restores else {
            return;
        };
        let State::Running(reducer) = &mut self.state else {
            return;
        };
        let saved = match reducer.saved() {
            None => return,
            Some(Ok(saved)) => saved,
            Some(Err(unsaved)) => {
                self.shell.miss(unsaved);
                return;
            }
        };
        let tickets = std::mem::take(&mut self.shell.tickets);
        match self.shell.restored(&saved) {
            Ok(restored) => {
                std::mem::forget(std::mem::replace(reducer.as_mut(), restored));
                std::mem::forget(tickets);
                self.restores = Some(count.saturating_add(1));
            }
            Err(error) => {
                self.shell.tickets = tickets;
                self.shell.miss(error);
            }
        }
    }

    /// How many times the checkpoint check restored Core; 0 where it does
    /// not run.
    #[must_use]
    pub fn restored(&self) -> usize {
        self.restores.unwrap_or_default()
    }

    /// Breaks the one rule on purpose
    /// ([`crate::Options::deliver_before_start`]): the hand-off Core's
    /// `take` at `place`, before its start point, took is delivered again
    /// to the restored Core, from its recorded content.
    pub(crate) fn take_again(&mut self, place: usize) {
        if let Some(Kind::Take(take)) = self.shell.line(place) {
            self.turn(Check::Own, Woke::Take(take, None));
        }
    }
}

impl Replaying {
    /// Core's reducer restored from `saved`, its pending launches'
    /// tickets held for their `Launched` or `LaunchFailed`, its restored
    /// pipes dropped to the replay's `stray`, and its idle waiters
    /// answering into the replay's answers.
    fn restored(&mut self, saved: &Saved) -> Result<Reducer, Unrestorable> {
        let replies = self.replies.clone();
        let answers = move |_: RequestNumber, answered: Answered<Idleness>| {
            // The receiver lives as long as the replay.
            let _ = replies.send(format!("{answered:?}"));
        };
        let supplied = Restoring::new(Arc::new(stray), Arc::new(answers));
        let (reducer, launches) = Reducer::restore(saved, supplied)?.into_parts();
        self.tickets = launches
            .into_iter()
            .map(|ticket| (ticket.generation(), ticket))
            .collect();
        Ok(reducer)
    }
}
