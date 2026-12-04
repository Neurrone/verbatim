//! The step-runner: polls the queue's jobs, one at a time, and judges what
//! ends the front one's wait.

use std::panic::Location;
use std::rc::Rc;
use std::sync::mpsc::Sender;
use std::task::{Context, Waker};

use verbatim_model::HANDLING_DEADLINE;
use verbatim_model::peer::batch::Op;
use verbatim_model::peer::{
    AbortedBy, CancelReason, EndReason, OneShot, RequestNumber, Time, Unanswered,
};

use super::{Decision, Defect, Driver, Effect, Shared};
use crate::features;
use crate::machinery::cx::{Cx, Worked};
#[cfg(feature = "sim")]
use crate::machinery::kinds::Kind;
use crate::machinery::links::{Owner, Peer, Posed};
use crate::machinery::queue::{Entry, Front, Resume, Run, Waits, Work};
#[cfg(feature = "sim")]
use crate::machinery::reads::{Read, Reads};
use crate::machinery::tickets::after;
use crate::machinery::work::{ShellWork, WorkDone};

/// How many calls jobs may make in one step before the simulator takes it for
/// endless.
#[cfg(feature = "sim")]
const MOST_CALLS: u32 = 10_000;

/// What the driver does next.
enum Next {
    /// Goes on with the running job.
    Poll,
    /// Starts this job, which is at the front.
    Start(Work),
    /// Looks again.
    Again,
    /// Nothing, until the next step.
    Idle,
}

impl Driver {
    /// Runs jobs until the front one waits for something outside, or none
    /// is left.
    pub(super) fn run(&mut self) {
        loop {
            let next = self.cx.shared.borrow_mut().next();
            match next {
                Next::Poll => self.poll(),
                Next::Start(work) => {
                    let cx = Cx {
                        shared: Rc::clone(&self.cx.shared),
                    };
                    self.jobs.push(Box::pin(async move {
                        match work {
                            Work::Job(job) => job.run(cx).await,
                            Work::Wake(wake) => features::wake(wake, cx).await,
                        }
                    }));
                }
                Next::Again => {}
                Next::Idle => return,
            }
        }
    }

    /// Runs the front job to its next wait or its end. What it holds then goes
    /// with the state free, since that may use its context.
    fn poll(&mut self) {
        #[cfg(feature = "sim")]
        self.cx.shared.borrow_mut().judge_reads(Reads::resumed);
        let mut context = Context::from_waker(Waker::noop());
        let job = self.jobs.last_mut();
        let over = job.is_none_or(|job| job.as_mut().poll(&mut context).is_ready());
        if over || self.cx.shared.borrow_mut().strays() {
            drop(self.jobs.pop());
            self.cx.shared.borrow_mut().core.queue.end_front();
        }
        #[cfg(feature = "sim")]
        self.cx.shared.borrow_mut().judge_reads(Reads::stopped);
    }
}

impl Shared {
    /// What the driver does next.
    fn next(&mut self) -> Next {
        self.take_notices();
        match self.core.queue.front().map(|front| &front.run.waits) {
            Some(Waits::Nothing) => Next::Poll,
            Some(_) => {
                if self.aborted() {
                    Next::Again
                } else {
                    Next::Idle
                }
            }
            None => {
                if self.core.queue.resume() {
                    Next::Again
                } else {
                    self.start().map_or(Next::Idle, Next::Start)
                }
            }
        }
    }

    /// Puts the next entry at the front, if there is one.
    fn start(&mut self) -> Option<Work> {
        let next = self.core.queue.next()?;
        self.core.queue.begin(Front {
            fence: next.fence,
            key: next.key,
            job: match &next.work {
                Work::Job(job) => job.name(),
                Work::Wake(_) => "wake",
            },
            at: None,
            run: Run {
                waits: Waits::Nothing,
                began: None,
                #[cfg(feature = "sim")]
                reads: Reads::default(),
            },
        });
        Some(next.work)
    }

    /// Whether the job that just stopped waits for nothing of its context's,
    /// and so can never go on. A paused one has left the front.
    fn strays(&mut self) -> bool {
        let front = self.core.queue.front();
        let strays = front.is_some_and(|front| matches!(front.run.waits, Waits::Nothing));
        if strays {
            self.log(Decision::Defect(Defect::StrayWait));
        }
        strays
    }

    // The front job's waits.

    /// Asks `peer` for the front job, which waits at `at` for `answer`.
    pub(in crate::machinery) fn ask_front<B: OneShot>(
        &mut self,
        at: &'static Location<'static>,
        peer: Peer,
        batch: B,
        answer: Sender<Result<B::Answer, Unanswered>>,
    ) {
        let number = self.core.mint();
        let posed = Posed::new(batch, number, self.core.timers.drops(), move |outcome| {
            let _ = answer.send(outcome);
        });
        let mut steps = posed.steps.iter();
        let watches = steps.any(|step| matches!(step.op, Op::WaitForCaret(_)));
        let Some(front) = self.core.queue.front_mut() else {
            return;
        };
        front.at = Some(at);
        front.run.waits = if watches {
            Waits::CaretWatch(number)
        } else {
            Waits::Answer(number)
        };
        let began = *front.run.began.get_or_insert(self.core.now);
        self.ask_at(peer, posed, after(began, HANDLING_DEADLINE));
    }

    /// Pauses the front job, which waits at `at`, while what is pending runs.
    pub(in crate::machinery) fn pause_front(
        &mut self,
        at: &'static Location<'static>,
        resume: Sender<()>,
    ) {
        if let Some(front) = self.core.queue.front_mut() {
            front.at = Some(at);
            front.run.began = None;
        }
        #[cfg(feature = "sim")]
        self.before_pause();
        self.core.queue.pause(Resume(resume));
    }

    /// Begins `work` for the front job, which waits at `at` for what
    /// `deliver` hands it.
    pub(in crate::machinery) fn begin_work(
        &mut self,
        at: &'static Location<'static>,
        work: ShellWork,
        deliver: Worked,
    ) {
        let number = self.core.mint();
        let now = self.core.now;
        if let Some(front) = self.core.queue.front_mut() {
            front.at = Some(at);
            front.run.began = Some(now);
            front.run.waits = Waits::Work(number, deliver);
        }
        let not_after = after(now, HANDLING_DEADLINE);
        self.effects.push(Effect::Work(number, work, not_after));
    }

    /// Asks for the front entry, unless its chain's due time has passed or
    /// something that ends its caret watch waits already.
    fn ask_at(&mut self, peer: Peer, posed: Posed<()>, due: Time) {
        let why = if let Some((number, by)) = self.ends_watch() {
            self.log(Decision::Aborted(number, by));
            Unanswered::Ended(EndReason::Aborted(by))
        } else if due <= self.core.now {
            Unanswered::NotResponding
        } else {
            self.ask(peer, posed, due, Owner::Front);
            return;
        };
        (posed.deliver)(Err(why));
        if let Some(front) = self.core.queue.front_mut() {
            front.run.waits = Waits::Nothing;
        }
    }

    /// The caret watch the front entry waits for, with what ends it.
    fn ends_watch(&self) -> Option<(RequestNumber, AbortedBy)> {
        let Waits::CaretWatch(number) = self.core.queue.front()?.run.waits else {
            return None;
        };
        Some((number, self.core.queue.ends_watch()?))
    }

    /// Ends the front entry's caret watch if something that waits ends it;
    /// whether it did.
    fn aborted(&mut self) -> bool {
        let Some((number, by)) = self.ends_watch() else {
            return false;
        };
        self.log(Decision::Aborted(number, by));
        let why = Unanswered::Ended(EndReason::Aborted(by));
        self.withdraw(number, CancelReason::Withdrawn, why);
        true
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
            && let Waits::Work(_, deliver) = std::mem::replace(&mut front.run.waits, Waits::Nothing)
        {
            front.run.began = None;
            deliver(ending);
        }
    }
}

/// The world-change check.
#[cfg(feature = "sim")]
impl Shared {
    /// Has the front job's reads judged by Core, without its waiting line:
    /// what a job reads of that says what to do next, as whether to pump.
    fn judge_reads(&mut self, judge: impl FnOnce(&mut Reads, &crate::Core)) {
        let Some(front) = self.core.queue.front_mut() else {
            return;
        };
        let mut reads = std::mem::take(&mut front.run.reads);
        let line = std::mem::take(self.core.queue.line());
        judge(&mut reads, &self.core);
        *self.core.queue.line() = line;
        if let Some(front) = self.core.queue.front_mut() {
            front.run.reads = reads;
        }
    }

    /// The front job is about to pump.
    fn before_pause(&mut self) {
        self.judge_reads(Reads::stopped);
        if self.disturbs {
            for job in features::disturbances() {
                self.arrive(Kind::Other, job, None);
            }
        }
    }

    /// Counts a job's call, to fail a step that never ends.
    pub(in crate::machinery) fn count_call(&mut self) {
        self.calls = self.calls.saturating_add(1);
        // Once, since what the job holds may call as it is let go of.
        assert_ne!(self.calls, MOST_CALLS, "a step never ends");
    }

    /// Keeps the front job's read `read`.
    pub(in crate::machinery) fn keep_read(&mut self, read: Read) {
        if let Some(front) = self.core.queue.front_mut() {
            front.run.reads.made(read);
        }
    }

    /// Logs what the front job, which acts, carried across its last wait.
    pub(in crate::machinery) fn log_carried(&mut self) {
        let Some(front) = self.core.queue.front_mut() else {
            return;
        };
        let (carried, point) = (front.run.reads.carried(), front.point());
        for at in carried {
            self.log(Decision::Defect(Defect::Carried(at, point)));
        }
    }
}
