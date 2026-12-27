//! Which of a world's lines the replay runs.

use verbatim_recording::line::Kind;

use super::World;
use crate::recording::{ReaderThread, Role};

impl World {
    /// Whether the replay runs the turn that holds the line at `place`: one
    /// of a thread it runs, begun at a line that begins a turn, or at a
    /// root's first line, and not before its thread's start point. A callback
    /// that panicked live is not run again. A reader the replay does not run at
    /// all is the caller's to know.
    #[must_use]
    pub fn runs_line(&self, place: usize) -> bool {
        let Some(role) = self.role_at(place) else {
            return false;
        };
        let begins = |began: usize| {
            let kind = self.process.lines.get(began).map(|line| &line.kind);
            self.process.begins_turn_at(began)
                || role == Role::Reader(ReaderThread::Root) && matches!(kind, Some(Kind::Thread(_)))
        };
        role != Role::World
            && self.process.began(place).is_some_and(begins)
            && !self.turn_before_start(place)
            && !self.process.in_dropped(place)
    }

    /// What the thread that wrote the line at `place` is.
    pub(crate) fn role_at(&self, place: usize) -> Option<Role> {
        let thread = self.process.thread_of(place)?;
        self.process.threads.get(&thread).map(|thread| thread.role)
    }
}
