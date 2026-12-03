//! The step-runner: polls the queue's jobs, one at a time, and judges what
//! ends the front one's wait.

use std::task::{Context, Poll, Waker};

use verbatim_model::peer::{CancelReason, EndCause, EndReason, RequestNumber, Time, Unanswered};
use verbatim_model::{HANDLING_DEADLINE, WindowHandle};

use super::{Decision, Defect, Driver, Effect, reason};
use crate::features::{self, Stage};
use crate::machinery::cx::{Cx, Wanted};
use crate::machinery::ids::EntryIds;
use crate::machinery::links::{Owner, Peer, Posed};
use crate::machinery::queue::{Entry, Front, Resume, Run, Waits, Work};
use crate::machinery::tickets::Ends;
use crate::machinery::turn::{Turn, after};
use crate::machinery::work::WorkDone;

impl Driver {
    /// Runs jobs until the front one waits for something outside, or none
    /// is left.
    pub(super) fn run(&mut self) {
        loop {
            self.take_dropped();
            self.foreground_left();
            let front = self.core.queue.front();
            let ran = match front.map(|front| &front.run.waits) {
                Some(Waits::Nothing) => {
                    self.poll();
                    true
                }
                Some(_) => self.withdrawn(),
                None => self.core.queue.resume() || self.start(),
            };
            if !ran {
                return;
            }
        }
    }

    /// Starts the next entry; whether there was one.
    fn start(&mut self) -> bool {
        let Some(next) = self.core.queue.next() else {
            return false;
        };
        let cx = Cx::new(self.wanted.0.clone());
        self.core.queue.begin(Front {
            fence: next.fence,
            ids: next.ids,
            stage: None,
            run: Run {
                future: match next.work {
                    Work::Job(job) => job.run(cx),
                    Work::Wake(wake) => features::wake(wake, cx),
                },
                waits: Waits::Nothing,
                withdrawn: Vec::new(),
                due: None,
            },
        });
        true
    }

    /// Runs the front job to its next wait, and does what it wants there.
    fn poll(&mut self) {
        let Some(front) = self.core.queue.front_mut() else {
            return;
        };
        let mut context = Context::from_waker(Waker::noop());
        if let Poll::Ready(_ended) = front.run.future.as_mut().poll(&mut context) {
            self.core.queue.end_front();
            return;
        }
        match self.wanted.1.try_recv() {
            Ok(Wanted::Access(access)) => {
                let mut turn = Turn::new(&mut self.core);
                access(&mut turn);
                let emitted = turn.emitted;
                self.emit(emitted);
            }
            Ok(Wanted::Ask(stage, _, _)) if front.run.withdrawn.contains(&stage) => {
                self.fail(Defect::AskedAgain(stage));
            }
            Ok(Wanted::Ask(stage, peer, pose)) => {
                front.stage = Some(stage);
                let first = after(self.core.now, HANDLING_DEADLINE);
                let due = *front.run.due.get_or_insert(first);
                let (number, opens) = (self.core.mint(), self.core.mint());
                if let Some(front) = self.core.queue.front_mut() {
                    front.run.waits = Waits::Answer(number);
                }
                let none = EntryIds::default();
                let ids = self.core.queue.front().map_or(&none, |front| &front.ids);
                let posed = pose(ids, number, opens);
                self.ask_at(stage, peer, posed, due);
            }
            Ok(Wanted::Pending(stage, resume)) => {
                front.stage = Some(stage);
                front.run.withdrawn.clear();
                front.run.due = None;
                self.core.queue.pause(Resume(resume));
            }
            Ok(Wanted::Work(stage, work, deliver)) => {
                front.stage = Some(stage);
                front.run.due = None;
                let number = self.core.mint();
                let waits = Waits::Work(number, self.front_window(), deliver);
                if let Some(front) = self.core.queue.front_mut() {
                    front.run.waits = waits;
                }
                let not_after = after(self.core.now, HANDLING_DEADLINE);
                self.effects.push(Effect::Work(number, work, not_after));
            }
            Err(_) => self.fail(Defect::StrayWait),
        }
    }

    /// Ends the running job.
    fn fail(&mut self, defect: Defect) {
        self.log(Decision::Defect(defect));
        self.core.queue.end_front();
    }

    /// Asks for the front entry, unless its chain's due time has passed or a
    /// cause of its stage's holds already.
    fn ask_at(&mut self, stage: Stage, peer: Peer, posed: Posed, due: Time) {
        let window = posed.window;
        let mut causes = stage.ends_on().iter().copied();
        let why = if let Some(cause) = causes.find(|cause| self.holds(*cause, window)) {
            self.log(Decision::Withdrawn(stage, cause));
            Unanswered::Ended(EndReason::Withdrawn(cause))
        } else if due <= self.core.now {
            Unanswered::NotResponding
        } else {
            self.ask(peer, posed, due, None);
            return;
        };
        (posed.deliver)(Err(why));
        if let Some(front) = self.core.queue.front_mut() {
            front.run.waits = Waits::Nothing;
            front.run.withdrawn.push(stage);
        }
    }

    /// Whether `cause` holds for a request judged by `window`.
    fn holds(&self, cause: EndCause, window: Option<verbatim_model::request::NodeWindow>) -> bool {
        match cause {
            EndCause::ForegroundLeft => self
                .core
                .queue
                .foreground()
                .zip(window)
                .is_some_and(|(foreground, window)| !foreground.holds(&window)),
            EndCause::LaterKey | EndCause::PendingFocus => self.core.queue_view().raises(cause),
        }
    }

    /// Ends what the front entry waits for if a cause of its stage's holds;
    /// whether one did.
    fn withdrawn(&mut self) -> bool {
        let Some(front) = self.core.queue.front() else {
            return false;
        };
        let Some(stage) = front.stage else {
            return false;
        };
        let causes = stage.ends_on();
        match &front.run.waits {
            Waits::Work(_, began, _) => {
                let left = causes.contains(&EndCause::ForegroundLeft);
                if !left || *began == self.front_window() {
                    return false;
                }
                self.log(Decision::Withdrawn(stage, EndCause::ForegroundLeft));
                self.work_ended(Err(Unanswered::NotResponding));
                true
            }
            Waits::Answer(number) => {
                let number = *number;
                let requests = self.core.links.requests().into_iter();
                let mut windows = requests.filter(|(each, _)| *each == number);
                let window = windows.next().and_then(|(_, out)| out.window);
                let mut causes = causes.iter().copied();
                let Some(cause) = causes.find(|cause| self.holds(*cause, window)) else {
                    return false;
                };
                self.log(Decision::Withdrawn(stage, cause));
                let why = Unanswered::Ended(EndReason::Withdrawn(cause));
                self.withdraw(number, reason(cause), why);
                if let Some(front) = self.core.queue.front_mut() {
                    front.run.withdrawn = vec![stage];
                }
                true
            }
            Waits::Nothing => false,
        }
    }

    /// Ends the records' requests whose windows the foreground has left.
    pub(super) fn foreground_left(&mut self) {
        let requests = self.core.links.requests().into_iter();
        let left: Vec<RequestNumber> = requests
            .filter(|(_, out)| {
                matches!(out.owner, Owner::Record(_, Ends::ForegroundLeft, _))
                    && self.holds(EndCause::ForegroundLeft, out.window)
            })
            .map(|(number, _)| number)
            .collect();
        for number in left {
            self.withdraw(
                number,
                CancelReason::ForegroundStop,
                Unanswered::NotResponding,
            );
        }
    }

    fn front_window(&self) -> Option<WindowHandle> {
        self.core.queue.foreground().map(|front| front.window)
    }

    pub(super) fn worked(&mut self, number: RequestNumber, done: Option<WorkDone>) {
        let front = self.core.queue.front();
        match front.map(|front| &front.run.waits) {
            Some(Waits::Work(awaited, ..)) if *awaited == number => {
                self.work_ended(done.ok_or(Unanswered::NotResponding));
            }
            _ => self.log(Decision::Late(number)),
        }
    }

    pub(super) fn work_ended(&mut self, ending: Result<WorkDone, Unanswered>) {
        if let Some(front) = self.core.queue.front_mut()
            && let Waits::Work(_, _, deliver) =
                std::mem::replace(&mut front.run.waits, Waits::Nothing)
        {
            deliver(ending);
        }
    }
}
