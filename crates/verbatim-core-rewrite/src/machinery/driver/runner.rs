//! The step-runner: polls the queue's jobs, one at a time, and judges what
//! ends the front one's wait.

use std::panic::Location;
use std::rc::Rc;
use std::sync::mpsc::Sender;
use std::task::{Context, Poll, Waker};

use verbatim_model::HANDLING_DEADLINE;
use verbatim_model::peer::plan::Prepared;
use verbatim_model::peer::{AbortedBy, Answers, CancelReason, RequestNumber, Time, Unanswered};

use super::{Decision, Defect, Driver, Effect, PlanFault, Shared};
#[cfg(feature = "sim")]
use crate::features;
use crate::features::Job;
use crate::machinery::cx::{Cx, Worked};
use crate::machinery::failure::{GaveUp, KeyEffect, WorkFailed};
use crate::machinery::keys::KeyState;
use crate::machinery::kinds::Kind;
use crate::machinery::links::{Deliver, Halt, Owner, Posed};
use crate::machinery::queue::{Entry, Front, Resume, Run, Task, Waits};
#[cfg(feature = "sim")]
use crate::machinery::reads::{Read, Reads};
use crate::machinery::settings::MultiPressTimeout;
use crate::machinery::thing::{Reader, Thing};
use crate::machinery::tickets::after;
use crate::machinery::work::{ShellWork, WorkDone};

/// How many calls jobs may make in one step before the simulator takes it for
/// endless.
#[cfg(feature = "sim")]
const MOST_CALLS: u32 = 10_000;

/// What a question waits as, by its number, and what an abort of it answers;
/// `None` for a question no abort ends.
pub(in crate::machinery) type WaitsFor<F> =
    (fn(RequestNumber, Time) -> Waits, fn(AbortedBy) -> Option<F>);

/// What the driver does next.
enum Next {
    /// Goes on with the front entry's job.
    Poll(Task),
    /// Looks again.
    Again,
    /// Nothing, until the next step.
    Idle,
}

impl Driver {
    /// Runs jobs until the front one waits for something outside, or none
    /// is left.
    pub(super) fn run(&mut self) {
        let shared = Rc::clone(&self.cx.shared);
        // A job is run on its first poll, with its front begun.
        let task = move |job: Job| {
            let cx = Cx::new(Rc::clone(&shared));
            Task::new(Box::pin(async move { job.run(cx).await }))
        };
        loop {
            let next = self.cx.shared.borrow_mut().next(&task);
            match next {
                Next::Poll(job) => self.poll(&job),
                Next::Again => {}
                Next::Idle => return,
            }
        }
    }

    /// Runs the front entry's job to its next wait or its end. One that
    /// ends goes with the state free and before its entry, since what it
    /// holds may use its context.
    fn poll(&mut self, job: &Task) {
        #[cfg(feature = "sim")]
        self.cx.shared.borrow_mut().judge_reads(Reads::resumed);
        let mut context = Context::from_waker(Waker::noop());
        let over = match job.poll(&mut context) {
            Poll::Ready(ended) => {
                if let Err(why) = ended {
                    self.cx.shared.borrow_mut().gave_up(why);
                }
                true
            }
            Poll::Pending => self.cx.shared.borrow_mut().strays(),
        };
        if over {
            drop(job.end());
            self.cx.shared.borrow_mut().core.queue.end_front();
        }
        #[cfg(feature = "sim")]
        self.cx.shared.borrow_mut().judge_reads(Reads::stopped);
    }
}

impl Drop for Driver {
    /// The started entries hold their jobs, and each job holds Core's
    /// records: they are dropped with the records free.
    fn drop(&mut self) {
        let started = self.cx.shared.borrow_mut().core.queue.take_started();
        drop(started);
    }
}

impl Shared {
    /// What the driver does next; a job begun is made a task by `task`.
    fn next(&mut self, task: &dyn Fn(Job) -> Task) -> Next {
        self.take_notices();
        match self
            .core
            .queue
            .front()
            .map(|front| (&front.run.waits, &front.task))
        {
            Some((Waits::Nothing { .. }, job)) => Next::Poll(job.clone()),
            Some(_) => {
                if self.aborted() {
                    Next::Again
                } else {
                    Next::Idle
                }
            }
            None => {
                if self.core.queue.resume() || self.start(task) {
                    Next::Again
                } else {
                    Next::Idle
                }
            }
        }
    }

    /// Puts the next entry at the front, its job made a task by `task`;
    /// whether there was one.
    fn start(&mut self, task: &dyn Fn(Job) -> Task) -> bool {
        let Some(next) = self.core.queue.next() else {
            return false;
        };
        // NVDA counts a press as its script starts (`scriptHandler.py` 283
        // to 291).
        // TODO(port): a command pressed again while its own job is paused in
        // a pump passes its key and runs nothing, uncounted, as NVDA does not
        // run a script from within itself (`scriptHandler.py` 275 to 278);
        // built with the first command that pumps.
        if next.kind == Kind::Command {
            let timeout = self.core.setting::<MultiPressTimeout>();
            self.core
                .presses
                .started(next.job.command(), self.core.now, timeout);
        }
        let name = next.job.name();
        self.core.queue.begin(Front {
            fence: next.fence,
            key: next.key,
            job: name,
            at: None,
            run: Run {
                waits: Waits::Nothing { chain: None },
                #[cfg(feature = "sim")]
                reads: Reads::default(),
            },
            task: task(next.job),
        });
        true
    }

    /// Whether the job that just stopped waits for nothing of its context's,
    /// and so can never go on. A paused one has left the front.
    fn strays(&mut self) -> bool {
        let front = self.core.queue.front();
        let strays = front.is_some_and(|front| matches!(front.run.waits, Waits::Nothing { .. }));
        if strays {
            self.log(Decision::Defect(Defect::StrayWait));
        }
        strays
    }

    /// The front job gave up, for this reason.
    pub(in crate::machinery) fn gave_up(&mut self, why: GaveUp) {
        if let Some(no_place) = why.no_place() {
            self.log(Decision::Defect(Defect::Plan(PlanFault::no_place(
                no_place,
            ))));
        }
        if let Some(front) = self.core.queue.front() {
            self.log(Decision::GaveUp(front.job, front.point(), why));
        }
    }

    // The front job's waits.

    /// Asks about `about` for the front job, which waits at `at` for `answer`, as
    /// `waits` has it.
    pub(in crate::machinery) fn ask_front<
        A: Send + 'static,
        F: From<Unanswered> + Send + 'static,
    >(
        &mut self,
        at: &'static Location<'static>,
        about: Thing,
        asked: Prepared<A, F>,
        answer: Sender<Result<A, F>>,
        (waits, aborted): WaitsFor<F>,
    ) {
        let number = self.core.mint();
        let drops = self.core.timers.drops();
        let asked = asked.with_verdicts(|| self.core.walk_verdicts(about.window.as_ref()));
        let posed = Posed::new(
            asked,
            about.window,
            number,
            drops,
            aborted,
            move |outcome| {
                let _ = answer.send(outcome);
            },
        );
        let Some(front) = self.core.queue.front_mut() else {
            return;
        };
        front.at = Some(at);
        let began = match front.run.waits {
            Waits::Nothing { chain: Some(began) } => began,
            _ => self.core.now,
        };
        front.run.waits = waits(number, began);
        self.ask_at(about.reader, posed, after(began, HANDLING_DEADLINE));
    }

    /// Sends the front job's key, and asks `question` about `about`, unless
    /// the program had the key already or never will.
    pub(in crate::machinery) fn send_key_then_ask(
        &mut self,
        at: &'static Location<'static>,
        about: Thing,
        question: Prepared<Answers>,
        answer: Sender<Result<Answers, KeyEffect>>,
    ) {
        let why = match self.pass_key() {
            Some(KeyState::Held) => {
                let question = question.map_failure::<KeyEffect>();
                let waits: WaitsFor<KeyEffect> = (
                    |number, began| Waits::CaretWatch { number, began },
                    |by| Some(KeyEffect::Ended(by)),
                );
                return self.ask_front(at, about, question, answer, waits);
            }
            Some(KeyState::Sent) | None => KeyEffect::KeySent,
            Some(KeyState::Dropped) => KeyEffect::NeverSent,
        };
        if let Some(front) = self.core.queue.front_mut() {
            front.at = Some(at);
        }
        let _ = answer.send(Err(why));
    }

    /// Pauses the front job, which waits at `at`, while what is pending runs.
    pub(in crate::machinery) fn pause_front(
        &mut self,
        at: &'static Location<'static>,
        resume: Sender<()>,
    ) {
        if let Some(front) = self.core.queue.front_mut() {
            front.at = Some(at);
            front.run.waits.end_chain();
        }
        #[cfg(feature = "sim")]
        self.before_pause();
        self.core.queue.pause(Resume(resume));
    }

    /// Pauses the front job, which waits at `at`, while the waiting results
    /// of `of` run.
    pub(in crate::machinery) fn pause_front_for(
        &mut self,
        at: &'static Location<'static>,
        of: crate::machinery::focus::WatchPump,
        resume: Sender<()>,
    ) {
        if let Some(front) = self.core.queue.front_mut() {
            front.at = Some(at);
            front.run.waits.end_chain();
        }
        #[cfg(feature = "sim")]
        self.judge_reads(Reads::stopped);
        self.core.queue.pause_for(of, Resume(resume));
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
            front.run.waits = Waits::Work {
                number,
                began: now,
                deliver,
            };
        }
        let not_after = after(now, HANDLING_DEADLINE);
        self.effects.push(Effect::Work(number, work, not_after));
    }

    /// Asks for the front entry, unless its chain's due time has passed or
    /// something that ends its caret watch waits already.
    fn ask_at(&mut self, reader: Reader, posed: Posed<Deliver<()>>, due: Time) {
        let why = if let Some((number, by)) = self.ends_watch() {
            self.log(Decision::Aborted(number, by));
            Halt::Aborted(by)
        } else if due <= self.core.now {
            Unanswered::NotResponding.into()
        } else {
            self.ask(reader, posed, Some(due), Owner::Front);
            return;
        };
        (posed.deliver)(Err(why));
        if let Some(front) = self.core.queue.front_mut()
            && let Some(answered) = front.run.waits.answered()
        {
            front.run.waits = answered;
        }
    }

    /// The caret watch the front entry waits for, with what ends it.
    fn ends_watch(&self) -> Option<(RequestNumber, AbortedBy)> {
        let Waits::CaretWatch { number, .. } = self.core.queue.front()?.run.waits else {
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
        self.withdraw(number, CancelReason::Withdrawn, Halt::Aborted(by));
        true
    }

    pub(super) fn worked(&mut self, number: RequestNumber, done: Option<WorkDone>) {
        let front = self.core.queue.front();
        match front.map(|front| &front.run.waits) {
            Some(Waits::Work {
                number: awaited, ..
            }) if *awaited == number => {
                self.work_ended(done.ok_or(WorkFailed::NotStarted));
            }
            _ => self.log(Decision::Late(number)),
        }
    }

    pub(super) fn work_ended(&mut self, ending: Result<WorkDone, WorkFailed>) {
        if let Some(front) = self.core.queue.front_mut()
            && matches!(front.run.waits, Waits::Work { .. })
            && let Waits::Work { deliver, .. } =
                std::mem::replace(&mut front.run.waits, Waits::Nothing { chain: None })
        {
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
                self.queue(job);
            }
            self.queue(crate::machinery::focus::disturbance());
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

    /// Logs a decision the front job made at `at` after a wait, which is no
    /// first turn's ([`Cx::decide`]).
    #[cfg(feature = "sim")]
    pub(in crate::machinery) fn check_decided(
        &mut self,
        at: &'static std::panic::Location<'static>,
    ) {
        let point = self
            .core
            .queue
            .front()
            .and_then(super::super::queue::Front::point);
        if point.is_some() {
            self.log(Decision::Defect(Defect::DecidedLate(at, point)));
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
