//! The check made each half second while something is waited for, and what
//! Core judges by it alone, as NVDA's watchdog does (`watchdog.py` 206 to
//! 232): which windows are hung, whether the user has left what the running
//! job waits for, and which calls are in the way of a newer one
//! (ADR 0007, "The rewrite", "How a feature's control flow is written").

use std::rc::Rc;

use verbatim_model::{HANDLING_DEADLINE, ThreadId, TraceId, WindowHandle};
use verbatim_protocol::peer::EventThread;
use verbatim_protocol::peer::NodeWindow;
use verbatim_protocol::peer::{CancelReason, RequestNumber, Time, Unanswered, WinEventTell};

use super::{CHECK, Decision, Effect, Shared};
use crate::machinery::jobs::failure::WorkLeft;
use crate::machinery::jobs::queue::{self, Outside};
use crate::machinery::jobs::tickets::{Due, Timed, after};
use crate::machinery::processes::links::{CallPlace, GenerationRecord};

/// Which windows are in use, as Windows says when the shell answers a check.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InUse {
    root_owner: WindowHandle,
    thread: ThreadId,
}

impl InUse {
    /// What is in use with `root_owner` the root owner of the window in front,
    /// a ghost taken as the hung window it stands for, and `thread` the thread
    /// with the keyboard focus, or that window's own when no window has it.
    #[must_use]
    pub const fn new(root_owner: WindowHandle, thread: ThreadId) -> Self {
        Self { root_owner, thread }
    }

    /// Whether `window` is in use.
    pub(in crate::machinery) fn holds(&self, window: &NodeWindow) -> bool {
        window.root_owner == self.root_owner || window.thread == self.thread
    }

    /// Whether the window that `tell` names is in use, by what the event says of
    /// it, before anything is read: a window that another owns, or a child, by its
    /// thread alone.
    pub(in crate::machinery) fn holds_event(&self, tell: &WinEventTell) -> bool {
        tell.ids.window == self.root_owner || tell.thread == EventThread::Known(self.thread)
    }
}

/// The next check.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(crate) enum Next {
    /// Nothing waits that it would judge.
    None,
    /// It is made once this timer is due.
    Due { _timer: Due },
    /// It was asked and not answered.
    Asked,
}

impl GenerationRecord {
    /// Stops the withdrawn requests in the way of one that has waited long
    /// enough at `now`, and gives the awaited ones in its way, each with its
    /// trace. One is in the way of a newer one about another window of its program, when its own
    /// is not in use.
    fn free(&mut self, in_use: &InUse, now: Time) -> Vec<(RequestNumber, TraceId)> {
        let awaited = self.out.iter().filter(|(_, out)| out.judged_by().is_some());
        let awaited =
            awaited.filter_map(|(number, out)| Some((*number, out.trace, out.sent, out.about()?)));
        let awaited: Vec<_> = awaited.collect();
        let in_the_way = |number: RequestNumber, about: &CallPlace| {
            let blocks = |(newer, _, sent, by): &(RequestNumber, TraceId, Time, CallPlace)| {
                *newer > number
                    && after(*sent, CHECK) <= now
                    && by.program == about.program
                    && by.window.top_level != about.window.top_level
            };
            !in_use.holds(&about.window) && awaited.iter().any(blocks)
        };
        let stopped = self
            .withdrawn
            .extract_if(.., |(number, about)| in_the_way(*number, about));
        let stops = stopped.map(|(number, _)| (number, CancelReason::ForegroundStop));
        self.cancels.extend(stops);
        let left = awaited.iter();
        let left = left.filter(|(number, _, _, about)| in_the_way(*number, about));
        left.map(|(number, trace, ..)| (*number, *trace)).collect()
    }
}

impl Shared {
    /// Whether the running job waits for blocking work. It is asked between
    /// polls, as a step ends, when no job may be running.
    fn works(&self) -> bool {
        matches!(self.jobs.awaited(), Some((Outside::Work(..), _)))
    }

    /// Has the next check made while it would judge anything.
    pub(super) fn plan_check(&mut self) {
        let judges = self.works() || !self.core.links.judged().is_empty();
        match self.core.reducer.check {
            Next::None if judges => {
                let at = after(self.core.now, CHECK);
                let timer = self.core.timers.at(at, Timed::Check);
                self.core.reducer.check = Next::Due { _timer: timer };
            }
            Next::Due { .. } if !judges => self.core.reducer.check = Next::None,
            Next::None | Next::Due { .. } | Next::Asked => {}
        }
    }

    /// The check is due.
    pub(super) fn ask_check(&mut self) {
        self.core.reducer.check = Next::Asked;
        let judged = self.core.links.judged().into_iter();
        let windows = judged.map(|(number, window)| (number, window.handle));
        self.effects.push(Effect::Check(windows.collect()));
    }

    /// The shell answers the check: the windows of the requests `hung` are
    /// hung, and `in_use` says which are in use, `None` with none in front.
    pub(super) fn checked(&mut self, hung: Vec<RequestNumber>, in_use: Option<InUse>) {
        self.core.reducer.check = Next::None;
        for number in hung {
            let why = Unanswered::NotResponding.into();
            self.withdraw(number, CancelReason::Withdrawn, why);
        }
        let focus = self
            .core
            .focus
            .focused()
            .map(|focus| focus.window().clone());
        self.give_up(in_use, focus.clone());
        let Some(in_use) = in_use else {
            return;
        };
        // Stopping a call loses the objects its worker has, the focus's too.
        let spared = focus.filter(|window| in_use.holds(window));
        let spared = spared.and_then(|_| self.core.focus.reader());
        let now = self.core.now;
        let mut stopped = Vec::new();
        for (reader, up) in self.core.links.all_up() {
            if Some(reader) != spared {
                stopped.extend(up.free(&in_use, now));
            }
        }
        for (number, trace) in stopped {
            self.log_of(trace, Decision::Left(number));
            let why = Unanswered::Left.into();
            self.withdraw(number, CancelReason::ForegroundStop, why);
        }
    }

    /// Ends the running job's wait if it has lasted long enough and the user
    /// has left both its window and the focus's. A read of a focus that is not
    /// committed ends too once the user has left its window and a newer focus
    /// or foreground of a window in use waits behind it, which says that they
    /// are back where the focus is. With no focus, blocking work
    /// is ended by time alone, or it could silence Verbatim as it starts.
    /// It runs between polls, from the check's answer, which can come with
    /// no job running.
    fn give_up(&mut self, in_use: Option<InUse>, focus: Option<NodeWindow>) {
        let Some(front) = self.jobs.front() else {
            return;
        };
        let turn = Rc::clone(&front.turn);
        let newer = in_use.is_some_and(|in_use| {
            let read = turn.borrow().uncommitted();
            let waits =
                |read| queue::newer_focus_waits(&self.jobs, &self.core.queue, read, &in_use);
            read.is_some_and(waits)
        });
        let now = self.core.now;
        let trace = turn.borrow().trace();
        let lasted = |began, time| after(began, time) <= now;
        let left = |window: &NodeWindow| in_use.is_some_and(|in_use| !in_use.holds(window));
        let work_over = |on: &Outside, began| {
            matches!(on, Outside::Work(..))
                && match &focus {
                    Some(focus) => left(focus) && lasted(began, CHECK),
                    None => lasted(began, HANDLING_DEADLINE),
                }
        };
        if let Some((Outside::Work(number, deliver), began, _turn)) = self.end_front_wait(work_over)
        {
            let counted = turn.borrow_mut().worked(began, now);
            self.spoiled(trace, counted);
            self.log_of(trace, Decision::Left(number));
            deliver(Err(WorkLeft));
        } else if let Some((Outside::Answer(number) | Outside::CaretPass(number), began)) =
            self.jobs.awaited()
        {
            let number = *number;
            let judged = self.core.links.judged().into_iter();
            let mut own = judged.filter(|(each, _)| *each == number);
            let left = own.next().is_some_and(|(_, window)| left(&window))
                && (newer || focus.is_none_or(|focus| left(&focus)));
            if left && lasted(began, CHECK) {
                self.log_of(trace, Decision::Left(number));
                let why = Unanswered::Left.into();
                self.withdraw(number, CancelReason::Withdrawn, why);
            }
        }
        // Nothing else it may await is judged.
    }
}

#[cfg(test)]
mod tests {
    use verbatim_model::ThreadId;
    use verbatim_model::WindowHandle;
    use verbatim_protocol::peer::fixtures::window;

    use super::InUse;

    /// A window is in use by its root owner or its thread, which Windows
    /// always names: two windows whose threads it did not name were once
    /// taken for one thread's.
    #[test]
    fn a_window_is_in_use_by_its_root_owner_or_its_named_thread() {
        let thread = |id| ThreadId::new(id).expect("a thread");
        let mut other = window(7);
        other.thread = thread(3);
        assert!(!InUse::new(WindowHandle::of::<9>(), thread(4)).holds(&other));
        assert!(InUse::new(WindowHandle::of::<9>(), thread(3)).holds(&other));
        assert!(InUse::new(WindowHandle::of::<7>(), thread(4)).holds(&other));
    }
}
