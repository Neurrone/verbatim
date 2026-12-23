//! Which of a world's lines the replay runs.

use verbatim_recording::line::Kind;

use super::World;
use crate::recording::{ReaderThread, Role};

impl World {
    /// Whether the replay runs the turn that holds the line at `place`: one
    /// of a thread it runs, begun at a line that begins a turn, or at a
    /// root's first line, and not before its thread's start point. A reader
    /// the replay does not run at all is the caller's to know.
    #[must_use]
    pub fn runs_line(&self, place: usize) -> bool {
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
        role != Role::World
            && self.process.began(place).is_some_and(begins)
            && !self.turn_before_start(place)
    }
}
