//! Core's own timer in the replay: the turn of a `due` line, and which
//! turns make a check of their own before their take, as Core's loop does
//! (`verbatim_core_shell_logic::serve`).

use verbatim_recording::line::{Kind, Take};

use super::{Core, Woke};

/// The check of Core's own timer before a turn's take.
#[derive(Clone, Copy, Debug)]
pub(super) enum Check {
    /// The turn makes it.
    Own,
    /// The turn of the `due` line before it made it.
    Made,
}

impl Core {
    /// The step of Core's own timer its `due` line at `place` records,
    /// from a wake that brought nothing, unless the check before an input
    /// already made it.
    pub fn due_line(&mut self, place: usize) {
        if self.shell.world.borrow().consumed(self.thread, place) {
            return;
        }
        self.shell.begin(self.thread, place);
        let dues = self.shell.dues;
        self.turn(Check::Own, Woke::Due);
        if self.shell.dues == dues {
            self.shell
                .world
                .borrow()
                .departure("a step of Core's timer the replayed Core found not due");
        }
    }

    /// Whether the turn of `take`, at `place`, makes a check of its own.
    /// Core's loop writes a message's `take` after its check, so one with no
    /// clock read left before it was taken by the wake whose check its
    /// `due` line made already: a message that came as the timer fell due.
    pub(super) fn check_of(&self, take: &Take, place: usize) -> Check {
        let world = self.shell.world.borrow();
        let process = world.process();
        let message = matches!(take, Take::Line(number)
            if process
                .place(number.get())
                .and_then(|sent| process.lines.get(sent))
                .is_some_and(|line| matches!(line.kind, Kind::Receive(_))));
        if message && !world.clock_before(place) {
            Check::Made
        } else {
            Check::Own
        }
    }
}
