//! What a world knows of the part's hand-offs: which of its lines the replay
//! runs, and what becomes of each recorded hand-off
//! ([`Deliveries`]).

use std::rc::Rc;

use verbatim_recording::line::Kind;

use super::World;
use crate::delivery::Delivery;
use crate::delivery::table::{At, Deliveries};
use crate::recording::{ReaderThread, Role};

impl World {
    /// Whether the replay runs the turn that holds the line at `place`: one
    /// of a thread it runs, begun at a line that begins a turn, or at a
    /// root's first line, and not before its thread's start point. A reader
    /// the replay does not run at all is the caller's to know.
    #[must_use]
    pub fn runs_line(&self, place: usize) -> bool {
        self.runs_in(place, |role| role != Role::World)
    }

    /// [`World::runs_line`], where `runs(role)` says whether the replay runs
    /// a thread of that role.
    fn runs_in(&self, place: usize, runs: impl Fn(Role) -> bool) -> bool {
        let thread = self.process.thread_of(place);
        let role = thread.and_then(|thread| self.process.threads.get(&thread));
        let Some(role) = role.map(|thread| thread.role) else {
            return false;
        };
        let begins = |began: usize| {
            let kind = self.process.lines.get(began).map(|line| &line.kind);
            self.process.begins_turn_at(began)
                || role == Role::Reader(ReaderThread::Root) && matches!(kind, Some(Kind::Thread(_)))
        };
        runs(role) && self.turn_began(place).is_some_and(begins) && !self.turn_before_start(place)
    }

    /// Sets what becomes of every recorded hand-off of its own process, a
    /// part of one: for a test of one process alone, whose log is written on
    /// unnamed threads, so that the thread it runs as the reader's root is
    /// run, as every thread is.
    #[cfg(test)]
    pub(crate) fn deliver_own(&mut self) {
        let process = [Rc::clone(&self.process)];
        let runs = |_, place| self.runs_in(place, |_| true);
        let deliveries = Deliveries::of_part(&process, runs);
        self.deliveries = Rc::new(deliveries);
    }

    /// Sets what becomes of every recorded hand-off of the part.
    pub fn deliver(&mut self, deliveries: Rc<Deliveries>) {
        self.deliveries = deliveries;
    }

    /// What becomes of the recorded hand-off at `at`; none for one no line
    /// records.
    #[must_use]
    pub fn delivery(&self, at: At) -> Option<Delivery> {
        self.deliveries.of(at)
    }
}
