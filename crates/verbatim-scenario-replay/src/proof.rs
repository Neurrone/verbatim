//! Which recorded line proves what of its live thread's turn: the one
//! `match` over every kind of line that says so, apart from which lines the
//! replay must use ([`crate::judge::must_use`]), since a line the replay
//! never owes may prove as much as one it does
//! (`docs/design/replay-by-types.md`, "How a thread's last turn ended").

use verbatim_recording::line::{Kind, PanicCatch, StopWhy, Stopped, Take};

use crate::core::{may_drain_keys, posted_from_outside};
use crate::recording::{Process, ReaderThread, Role, hand_of};

/// What a line past the one that begins its thread's turn proves of that turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Proof {
    /// That the turn ran to its end: its thread writes such a line only
    /// between two turns, or after its last.
    Ended,
    /// While the replay has yet to use it, that the live thread went on past
    /// whatever the replay does now.
    WentOn,
    /// Nothing.
    None,
}

impl Process {
    /// What the line at `place` proves of the turn of a thread of `role`'s
    /// whose lines are `turn`, the first the one that begins it.
    #[must_use]
    pub fn proof(&self, role: Role, turn: &[usize], place: usize) -> Proof {
        let Some(kind) = self.lines.get(place).map(|line| &line.kind) else {
            return Proof::None;
        };
        match kind {
            // Core's thread writes the hook's records as its wait returns, but
            // for a turn that may have drained them itself.
            Kind::Key(_) if self.may_drain_keys(turn) => Proof::None,
            // Posted on Core's own thread from outside its turns, and never by
            // the replay, so an unused one may as well have been posted before
            // what the replay does now as after it.
            Kind::Send(_) if hand_of(kind).is_some_and(posted_from_outside) => Proof::None,
            // A reader's main thread runs its start's effects and every turn
            // under a catch, so a panic outside one is its clean end's, or came
            // before its root's start.
            Kind::Panic(panic)
                if role == Role::Reader(ReaderThread::Root)
                    && panic.catch == PanicCatch::Uncaught =>
            {
                Proof::Ended
            }
            // Each thread that writes a part writes it between two turns, and
            // the one that serves the process writes its quit after its last.
            Kind::Checkpoint(_)
            | Kind::Key(_)
            | Kind::Stopped(Stopped { why: StopWhy::Quit }) => Proof::Ended,
            Kind::Send(_)
            | Kind::Take(_)
            | Kind::Delivered(_)
            | Kind::Unwritten(_)
            | Kind::Clock(_)
            | Kind::Refused(_)
            | Kind::Typed(_)
            | Kind::Call(_) => Proof::WentOn,
            // The replay matches no reference's making or release to its line,
            // so nothing says whether one came before what the replay does now.
            Kind::Release(_)
            | Kind::Copy(_)
            // An answer comes with its call, before what the replay does with
            // it. That the call returned proves the end of a callback that ran
            // inside it, which `World::callback_ended` asks by its place.
            | Kind::Returned(_)
            | Kind::Answer(_)
            // Its turn's own end (`TurnEnd::Panicked`).
            | Kind::Panic(_)
            // The log's own failure, at whichever line it came.
            | Kind::Stopped(Stopped { why: StopWhy::Failed(_) })
            // It begins its thread's turn, so none lies past the first line.
            | Kind::Receive(_)
            // Its process's and its thread's first lines, before any turn.
            | Kind::Process(_)
            | Kind::Thread(_)
            // It says how many lines were lost before it, and not which.
            | Kind::Gap(_)
            // On no thread: the finalizing of the log wrote them.
            | Kind::Cut(_)
            | Kind::End(_)
            // Speech's, audio's and the guardian's, none of whose threads is
            // run again.
            | Kind::Speech(_)
            | Kind::Synth(_)
            | Kind::Device(_)
            | Kind::Pass(_)
            | Kind::Generation(_)
            | Kind::Exit(_) => Proof::None,
        }
    }

    /// Whether the turn of Core's thread whose lines are `turn` may have
    /// written the hook's key records itself: by what it took
    /// ([`may_drain_keys`]), which may be anything where a dump's window lost
    /// its `send`, or as it dumped a child whose exit it could not wait for,
    /// which it posts itself first.
    fn may_drain_keys(&self, turn: &[usize]) -> bool {
        let kind = |place: usize| self.lines.get(place).map(|line| &line.kind);
        let took = turn.first().is_some_and(|place| {
            let Some(Kind::Take(Take::Line(sent))) = kind(*place) else {
                return false;
            };
            let Some(sent) = self.place(sent.get()) else {
                return true;
            };
            kind(sent).and_then(hand_of).is_some_and(may_drain_keys)
        });
        let mut sent = turn
            .iter()
            .filter_map(|place| kind(*place).and_then(hand_of));
        took || sent.any(crate::core::ends_unwaited)
    }
}
