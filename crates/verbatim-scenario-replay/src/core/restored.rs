//! Core restored in the replay (`books/dev/src/explanation/design/dumps.md`,
//! "Start points and the one rule"): from its root part, the reducer through
//! `Reducer::restore` and the shell's facts the part holds, by recording id; and
//! the checkpoint check, which at each quiet turn restores Core from its own
//! saved form and goes on with it.

use std::sync::Arc;

use verbatim_core_rewrite::{Answered, Idleness, Reducer, Restoring, Saved, Unrestorable};
use verbatim_core_shell_logic::checkpoint::{RootState, ShellFacts};
use verbatim_core_shell_logic::serve::Steps as _;
use verbatim_protocol::peer::RequestNumber;
use verbatim_recording::line::{Checkpoint, Kind, Part};
use verbatim_windows_calls::object::ObjectId;

use super::replaying::{Replaying, ToChildPipe};
use super::{Core, State};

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
                .wrong(format_args!("no root part of Core's at place {place}"));
            self.state = State::Unread;
            return;
        };
        let read =
            match serde_json::from_str::<RootState<'_, ShellFacts<ObjectId, (), ()>>>(state.text())
            {
                Ok(read) => read,
                Err(error) => {
                    self.shell
                        .wrong(format_args!("Core's root part does not read back: {error}"));
                    self.state = State::Unread;
                    return;
                }
            };
        let saved = read.saved();
        let shell = &mut self.shell;
        // Every part by name, so that a new one has a place here.
        let RootState {
            core: _,
            children,
            shell: facts,
            table,
        } = read;
        for child in children {
            let pipe = ToChildPipe::from_next(child.log, child.next);
            shell.children.insert(child.generation, pipe, child.log);
            // The part does not say whether a closed child's exit was
            // taken: one whose was has no later line of its end.
            if child.closed {
                let _ = shell.children.close(child.generation, |_| Some(()));
            }
        }
        shell.facts = facts;
        shell.table = table;
        shell.world.borrow_mut().start_at(place);
        shell.begin(self.thread, place);
        self.state = match self.shell.restored(&saved) {
            Ok(reducer) => {
                // The live shell published this one after its last step
                // before the part.
                self.shell.view = reducer.after().hook;
                State::Running(Box::new(reducer))
            }
            Err(error) => {
                self.shell.wrong(error);
                State::Unread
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
                self.shell.wrong(unsaved);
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
                self.shell.wrong(error);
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
    /// ([`crate::Options::deliver_again`]): the hand-off Core's
    /// `take` at `place`, before its start point, took is delivered again
    /// to the restored Core, from its recorded content.
    pub(crate) fn take_again(&mut self, place: usize) {
        if let Some(Kind::Take(take)) = self.shell.line(place) {
            self.take(&take, None);
        }
    }
}

impl Replaying {
    /// Core's reducer restored from `saved`, its pending launches'
    /// tickets held for their `Launched` or `LaunchFailed`, its restored
    /// pipes and idle waiters telling what launched and asked ones tell
    /// ([`super::finished`]).
    pub(super) fn restored(&mut self, saved: &Saved) -> Result<Reducer, Unrestorable> {
        let answer = self.finished.answer();
        let answers = move |_: RequestNumber, answered: Answered<Idleness>| answer(answered);
        let supplied = Restoring::new(Arc::new(self.finished.stray()), Arc::new(answers));
        let restored = Reducer::restore(saved, supplied).inspect_err(|_| {
            // What a restore that failed had made, dropped as it stopped.
            self.finished.discard();
        })?;
        let (reducer, launches) = restored.into_parts();
        self.tickets = launches
            .into_iter()
            .map(|ticket| (ticket.generation(), ticket))
            .collect();
        Ok(reducer)
    }
}
