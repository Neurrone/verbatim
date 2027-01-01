//! The check made each half second while something is waited for, and what
//! Core judges by it alone, as NVDA's watchdog does (`watchdog.py` 206 to
//! 232): which windows are hung, whether the user has left what the running
//! job waits for, and which calls are in the way of a newer one
//! (ADR 0007, "The rewrite", "How a feature's control flow is written").

use std::rc::Rc;

use verbatim_model::HANDLING_DEADLINE;
use verbatim_protocol::peer::NodeWindow;
use verbatim_protocol::peer::RequestNumber;

use super::{CHECK, Decision, Effect, Shared};
use crate::machinery::jobs::failure::WorkLeft;
use crate::machinery::jobs::queue::{self, Outside};
use crate::machinery::jobs::tickets::{Due, Timed, after};
use crate::machinery::processes::windows_in_use::InUse;
use crate::machinery::requests::Ending;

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
            self.end(number, Ending::TimedOut);
        }
        let focus = self
            .core
            .focus()
            .focused()
            .map(|focus| focus.window().clone());
        self.give_up(in_use, focus.clone());
        let Some(in_use) = in_use else {
            return;
        };
        // Stopping a call loses the objects its worker has, the focus's too.
        let spared = focus.filter(|window| in_use.holds(window));
        let spared = spared.and_then(|_| self.core.focus().reader());
        let links = &mut self.core.links;
        let stopped = links.in_the_way(in_use, spared, CHECK, self.core.now);
        for (number, trace) in stopped {
            self.log_of(trace, Decision::Left(number));
            self.end(number, Ending::InTheWay);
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
                self.end(number, Ending::Left);
            }
        }
        // Nothing else it may await is judged.
    }
}
