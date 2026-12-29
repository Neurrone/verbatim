//! The keys the replayed hook gave Core and Core never took, as the replay
//! ends. The recording says which of them it lost, and which still waited as it
//! ended:
//!
//! - All that reaches Core's thread waits in one queue, Core's port, which gives
//!   it in the order it was posted (`verbatim-core-shell`'s `ToCore`).
//! - The hook's thread handles one key at a time, so it had posted a key before
//!   it received the next one, whose line holds when. It had posted the last one
//!   before Core's thread, which waits for the hook's to end as it stops it, wrote
//!   its next line.
//! - An item's `send` or `receive` line is written before it is posted.
//! - What the queue gives Core as it leaves, it drops, but takes first, a key as any
//!   item (`verbatim-core-shell`'s `drop_item`).
//!
//! So a key that was posted before the line of an item that Core did take came
//! before that item in the queue: Core took it out and lost it, a miss. Any other
//! key is a note, as one may wait still as Core ends (ADR 0010, "The guardian").
//!
//! Limit: a key whose post Windows refused, which only a system out of memory
//! does, goes with a later one. It is a miss where Core took an item meanwhile and
//! ended before that later key.

use verbatim_core_shell_logic::act::OwnAct;
use verbatim_input::ToHook;
use verbatim_recording::ids::ThreadNo;
use verbatim_recording::line::{Kind, Sent, Take};
use verbatim_windows_calls::api::route::Route;

use crate::keys::Hook;
use crate::recording::Process;

use super::{Core, State};

/// The latest time at which the line of an item that Core's thread, `thread`,
/// took was written; none where it took none.
fn last_posted(process: &Process, thread: ThreadNo) -> Option<u64> {
    let lines = process.threads.get(&thread)?.lines.iter();
    let taken = lines.filter_map(|place| {
        let Kind::Take(Take::Line(number)) = &process.lines.get(*place)?.kind else {
            return None;
        };
        process.lines.get(process.place(number.get())?)
    });
    taken.map(|line| line.t).max()
}

/// When Core's thread, `thread`, had stopped the hook: the time of its next line
/// after that act's, but for a key's record; none where it did not, or wrote
/// nothing after.
fn hook_stopped(process: &Process, thread: ThreadNo) -> Option<u64> {
    let stops = serde_json::to_string(&OwnAct::Hook(ToHook::StopKeys)).ok()?;
    let lines = process.threads.get(&thread)?.lines.iter();
    let mut lines = lines.filter_map(|place| process.lines.get(*place));
    lines.find(|line| {
        matches!(&line.kind, Kind::Send(Sent::Hand { route: Route::CoreToHook, item, .. })
            if item.text() == stops)
    })?;
    let after = lines.find(|line| !matches!(line.kind, Kind::Key(_)))?;
    Some(after.t)
}

impl Core {
    /// Lists each key the replayed hook gave Core that Core never took, as the
    /// replay ends (the module's docs). None is listed of a Core whose replay a
    /// miss stopped before its log's end, which takes no key past it, nor from a
    /// later root part, where the hook is not run.
    pub fn keys_left(&self) {
        let Hook::Decided(keys) = &self.shell.hook else {
            return;
        };
        let never_ran = matches!(self.state, State::Unstarted(_));
        if never_ran || self.shell.world.borrow_mut().cut_short(self.thread) {
            return;
        }
        let world = self.shell.world.borrow();
        let last = last_posted(world.process(), self.thread);
        let stopped = hook_stopped(world.process(), self.thread);
        for (left, next) in keys.left() {
            let posted = next.or(stopped);
            if posted.zip(last).is_some_and(|(posted, last)| posted < last) {
                world.wrong(format_args!(
                    "{left}, which the hook gave Core, was never taken, though Core took what came after it"
                ));
            } else {
                world.untaken(left);
            }
        }
    }
}

#[cfg(test)]
mod tests;
