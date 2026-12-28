//! The step-runner: polls the queue's jobs, one at a time, and judges what
//! ends the front one's wait.

use std::cell::RefCell;
use std::panic::Location;
use std::rc::Rc;
use std::sync::mpsc::Sender;
use std::task::{Context, Poll, Waker};

use verbatim_model::HANDLING_DEADLINE;
use verbatim_protocol::peer::plan::Prepared;
use verbatim_protocol::peer::{Answers, CancelReason, RequestNumber, Time, Unanswered};

use super::{Decision, Defect, Effect, PlanFault, Reducer, Shared};
use crate::features::Job;
use crate::machinery::cx::{Cx, Worked};
use crate::machinery::drain;
use crate::machinery::failure::{GaveUp, KeyEffect, WorkFailed};
use crate::machinery::keys::KeyState;
use crate::machinery::kinds::Kind;
use crate::machinery::links::{Deliver, Halt, Owner, Posed};
use crate::machinery::pump::PUMP_MAX_DELAY;
use crate::machinery::queue::{Entry, Front, SharedTurn, Task, Turn, Waiting, Waits};
#[cfg(feature = "sim")]
use crate::machinery::reads::Reads;
use crate::machinery::started::Started;
use crate::machinery::thing::{Reader, Thing};
use crate::machinery::tickets::{Timed, after};
use crate::machinery::work::{ShellWork, Work, WorkAnswered, WorkDone};

/// How many calls jobs may make in one step before the `sim` build takes it for
/// endless.
#[cfg(feature = "sim")]
const MOST_CALLS: u32 = 10_000;

/// What a question waits as, by its number, and what its withdrawal by a
/// command answers; `None` for a question no command withdraws.
pub(in crate::machinery) type WaitsFor<F> = (fn(RequestNumber, Time) -> Waits, fn() -> Option<F>);

/// What the reducer does next.
enum Next {
    /// Goes on with the front entry's job, taken out of the queue for its
    /// poll.
    Poll(Front),
    /// Looks again.
    Again,
    /// Nothing, until the next step.
    Idle,
}

impl Reducer {
    /// Runs jobs until the front one waits for something outside, or none
    /// is left.
    pub(super) fn run(&mut self) {
        let shared = Rc::clone(&self.shared);
        // A job is run on its first poll, with its front begun.
        let task = move |job: Job, turn: SharedTurn| {
            let cx = Cx::new(Rc::clone(&shared), turn);
            Task::new(Box::pin(async move { job.run(cx).await }))
        };
        loop {
            let next = self.shared.borrow_mut().next(&task);
            match next {
                Next::Poll(front) => self.poll(front),
                Next::Again => {}
                Next::Idle => return,
            }
        }
    }

    /// Runs the front entry's job, which the poll holds, to its next wait or
    /// its end. One that ends goes with the state free, and before its
    /// turn, since what it holds may use its context.
    fn poll(&mut self, mut front: Front) {
        #[cfg(feature = "sim")]
        self.shared
            .borrow_mut()
            .judge_reads(&front.turn, Reads::resumed);
        let mut context = Context::from_waker(Waker::noop());
        let polled = front.task.poll(&mut context);
        let ended = self.shared.borrow_mut().polled(front, polled);
        if let Some(Front { task, turn }) = ended {
            drop(task);
            drop(turn);
        }
    }
}

impl Drop for Reducer {
    /// The started entries hold their jobs, and each job holds Core's
    /// records: they are dropped with the records free.
    fn drop(&mut self) {
        let started = self.shared.borrow_mut().jobs.take_started();
        drop(started);
    }
}

impl Shared {
    /// What the reducer does next; a job begun is made a task by `task`.
    fn next(&mut self, task: &dyn Fn(Job, SharedTurn) -> Task) -> Next {
        self.take_notices();
        if let Some(front) = self.jobs.take_polled() {
            return Next::Poll(front);
        }
        let more = if self.jobs.front().is_some() {
            self.aborted()
        } else if self.jobs.direct_first(&self.core.queue)
            && let Some(direct) = self.core.queue.take_ready_direct()
        {
            // No job runs: a ready direct job goes ahead of the paused and
            // the waiting, and of a pump asked for after it.
            self.begin_entry(direct, task);
            true
        } else {
            let now = self.core.now;
            let (resumed, spoiled) = self.jobs.resume(&mut self.core.queue, now);
            if let Some((trace, backwards)) = spoiled {
                self.spoiled(trace, Err(backwards));
            }
            resumed || self.start(task) || self.pump(task)
        };
        if more { Next::Again } else { Next::Idle }
    }

    /// Puts the next entry at the front, its job made a task by `task`;
    /// whether there was one.
    fn start(&mut self, task: &dyn Fn(Job, SharedTurn) -> Task) -> bool {
        let Some(next) = self.jobs.next(&self.core.queue) else {
            return false;
        };
        // NVDA counts a press as its script starts (`scriptHandler.py` 283
        // to 291).
        // TODO(port): a command pressed again while its own job is paused in
        // a pump passes its key and runs nothing, uncounted, as NVDA does not
        // run a script from within itself (`scriptHandler.py` 275 to 278);
        // built with the first command that pumps.
        if next.arrival.kind == Kind::Command {
            let timeout = self.core.settings.multi_press_timeout();
            self.core
                .presses
                .started(next.arrival.job.command(), self.core.now, timeout);
        }
        self.begin_entry(next, task);
        true
    }

    /// The round has run out with nothing running: a pump due now starts,
    /// the pump job at the front when MSAA events wait unsorted, and a
    /// delayed one asked during the round starts its timer; whether there is
    /// more to run.
    fn pump(&mut self, task: &dyn Fn(Job, SharedTurn) -> Task) -> bool {
        if self.jobs.any_paused() {
            return false;
        }
        let direct = self.core.queue.ready_direct_order();
        let core = &mut self.core;
        let at = after(core.now, PUMP_MAX_DELAY);
        let due = core
            .queue
            .round_ended(direct, || core.timers.at(at, Timed::Pump));
        if !due {
            // A direct job ready before the pump runs first.
            return direct.is_some();
        }
        if self.core.queue.start_pump() {
            // The pump runs on the trace of the oldest event it will sort,
            // or on one of its own with none left.
            let oldest = self.core.queue.oldest_unsorted();
            let cause = oldest.unwrap_or_else(|| self.own_cause());
            let job = drain::Job::pump().into();
            let entry = self.core.queue.pump_entry(job, cause, self.core.now);
            self.begin_entry(entry, task);
        }
        true
    }

    /// Puts `entry` at the front, its job made a task by `task`. Every entry
    /// starts here and only once, so this is where it is told to have, ahead
    /// of every effect of its job's.
    fn begin_entry(&mut self, entry: Waiting, task: &dyn Fn(Job, SharedTurn) -> Task) {
        let about = entry.arrival.job.about();
        let (turn, job) = Turn::started(entry, self.core.now);
        self.effects.push(Effect::Started(Started {
            trace: turn.trace(),
            at: turn.ran,
            job: turn.job,
            about,
        }));
        let turn = Rc::new(RefCell::new(turn));
        let task = task(job, Rc::clone(&turn));
        self.jobs.begin(Front { task, turn });
    }

    /// Moves the polled `front` on as `polled` says: one paused goes under
    /// the front, and one that waits goes back to it. One that ended, or
    /// that waits for nothing of its context's and so can never go on, is
    /// given back to be let go of.
    fn polled(&mut self, front: Front, polled: Poll<Result<(), GaveUp>>) -> Option<Front> {
        if let Poll::Ready(ended) = polled {
            if let Err(why) = ended {
                self.gave_up(&front.turn.borrow(), why);
            }
            self.jobs.pump_ended(&mut self.core.queue);
            return Some(front);
        }
        // A pause ends the job's chain.
        let waits = std::mem::replace(
            &mut front.turn.borrow_mut().run.waits,
            Waits::Nothing { chain: None },
        );
        match waits {
            Waits::Paused { resume, runs } => {
                #[cfg(feature = "sim")]
                self.judge_reads(&front.turn, Reads::stopped);
                let now = self.core.now;
                self.jobs
                    .hold(&mut self.core.queue, (front, resume, runs), now);
                None
            }
            Waits::Nothing { .. } => {
                let trace = front.turn.borrow().trace();
                self.log_of(trace, Decision::Defect(Defect::StrayWait));
                Some(front)
            }
            waits @ (Waits::Answer { .. }
            | Waits::CaretPass { .. }
            | Waits::Work { .. }
            | Waits::Sleep { .. }) => {
                front.turn.borrow_mut().run.waits = waits;
                #[cfg(feature = "sim")]
                self.judge_reads(&front.turn, Reads::stopped);
                self.jobs.begin(front);
                None
            }
        }
    }

    /// The job of `turn` gave up, for this reason.
    pub(in crate::machinery) fn gave_up(&mut self, turn: &Turn, why: GaveUp) {
        if let Some(no_place) = why.no_place() {
            let fault = Defect::Plan(PlanFault::no_place(no_place));
            self.log_of(turn.trace(), Decision::Defect(fault));
        }
        let trace = turn.trace();
        self.log_of(trace, Decision::GaveUp(turn.job, turn.point(), why));
    }

    // The running job's waits, each written on its own turn.

    /// Asks about `about` for the job of `turn`, which waits at `at` for
    /// `answer`, as `waits` has it.
    pub(in crate::machinery) fn ask_front<
        A: Send + 'static,
        F: From<Unanswered> + Send + 'static,
    >(
        &mut self,
        turn: &SharedTurn,
        at: &'static Location<'static>,
        about: Thing,
        asked: Prepared<A, F>,
        answer: Sender<Result<A, F>>,
        (waits, aborted): WaitsFor<F>,
    ) {
        let number = self.core.mint();
        let drops = self.core.timers.drops();
        let asked = asked.with_verdicts(|| self.core.walk_verdicts());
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
        let began = {
            let mut turn = turn.borrow_mut();
            turn.at = Some(at);
            let began = match turn.run.waits {
                Waits::Nothing { chain: Some(began) } => began,
                Waits::Nothing { .. }
                | Waits::Answer { .. }
                | Waits::CaretPass { .. }
                | Waits::Work { .. }
                | Waits::Sleep { .. }
                | Waits::Paused { .. } => self.core.now,
            };
            turn.run.waits = waits(number, began);
            began
        };
        self.ask_at(turn, about.reader, posed, after(began, HANDLING_DEADLINE));
    }

    /// Sends the key of the job of `turn` for a caret key's wait, unless
    /// the program had the key already or never will, which is why not.
    pub(in crate::machinery) fn send_caret_key(
        &mut self,
        turn: &SharedTurn,
    ) -> Result<(), KeyEffect> {
        match self.pass_key(turn.borrow().key()) {
            Some(KeyState::Held) => Ok(()),
            Some(KeyState::Sent) | None => Err(KeyEffect::KeySent),
            Some(KeyState::Dropped) => Err(KeyEffect::NeverSent),
        }
    }

    /// Asks `question` about `about` for a pass of a caret key's wait, a
    /// wait a command that joins ends at once.
    pub(in crate::machinery) fn caret_pass(
        &mut self,
        turn: &SharedTurn,
        at: &'static Location<'static>,
        about: Thing,
        question: Prepared<Answers>,
        answer: Sender<Result<Answers, KeyEffect>>,
    ) {
        let question = question.map_failure::<KeyEffect>();
        let waits: WaitsFor<KeyEffect> = (
            |number, began| Waits::CaretPass { number, began },
            || Some(KeyEffect::Withdrawn),
        );
        self.ask_front(turn, at, about, question, answer, waits);
    }

    /// Begins `work` for the job of `turn`, which waits at `at` for what
    /// `deliver` hands it.
    pub(in crate::machinery) fn begin_work(
        &mut self,
        turn: &SharedTurn,
        at: &'static Location<'static>,
        work: ShellWork,
        deliver: Worked,
    ) {
        let number = self.core.mint();
        let now = self.core.now;
        let trace = turn.borrow().trace();
        {
            let mut turn = turn.borrow_mut();
            turn.at = Some(at);
            turn.run.waits = Waits::Work {
                number,
                began: now,
                deliver,
            };
        }
        let not_after = after(now, HANDLING_DEADLINE);
        self.effects
            .push(Effect::Work(Work::new((number, trace), work, not_after)));
    }

    /// Asks for the job of `turn`, unless its chain's due time has passed
    /// or it is a caret pass's and a command waits already.
    fn ask_at(&mut self, turn: &SharedTurn, reader: Reader, posed: Posed<Deliver<()>>, due: Time) {
        let ends = self.withdraws(&turn.borrow().run.waits);
        let trace = turn.borrow().trace();
        let why = if let Some(number) = ends {
            self.log_of(trace, Decision::Aborted(number));
            Halt::Withdrawn
        } else if due <= self.core.now {
            Unanswered::NotResponding.into()
        } else {
            let turn = Rc::clone(turn);
            self.ask((reader, trace), posed, Some(due), move |deliver| {
                Owner::Front(deliver, turn)
            });
            return;
        };
        (posed.deliver)(Err(why));
        let mut turn = turn.borrow_mut();
        if let Some(answered) = turn.run.waits.answered() {
            turn.run.waits = answered;
        }
    }

    /// The caret pass's ask a job whose wait is `waits` waits for, when a
    /// command waits to withdraw it: only a command ends a pass's ask at
    /// once; a focus or a desktop switch is seen at
    /// the next pass, as NVDA's caret wait sees it (`editableText.py` 94 to
    /// 98).
    fn withdraws(&self, waits: &Waits) -> Option<RequestNumber> {
        let Waits::CaretPass { number, .. } = *waits else {
            return None;
        };
        self.jobs.command_waits().then_some(number)
    }

    /// Withdraws the front entry's caret pass's ask if a command waits;
    /// whether it did. It runs between polls.
    fn aborted(&mut self) -> bool {
        let front = self.jobs.front();
        let ends = front.and_then(|front| {
            let turn = front.turn.borrow();
            Some((self.withdraws(&turn.run.waits)?, turn.trace()))
        });
        let Some((number, trace)) = ends else {
            return false;
        };
        self.log_of(trace, Decision::Aborted(number));
        self.withdraw(number, CancelReason::Withdrawn, Halt::Withdrawn);
        true
    }

    /// Blocking work `number` ended. It is an input, taken between polls,
    /// which can come with no job running or with another awaiting: that is
    /// logged as late.
    pub(super) fn worked(&mut self, answered: WorkAnswered) {
        let (number, done) = answered.into_parts();
        let front = self.jobs.front();
        let now = self.core.now;
        let taken = front.and_then(|front| {
            let mut turn = front.turn.borrow_mut();
            let (_, began, deliver) = turn.run.waits.take_work(|awaited, _| awaited == number)?;
            let counted = turn.worked(began, now);
            Some((deliver, turn.trace(), counted))
        });
        match taken {
            Some((deliver, trace, counted)) => {
                let named = done.iter().flat_map(WorkDone::programs);
                for program in named {
                    self.learn(program);
                }
                deliver(done.ok_or(WorkFailed::NotStarted));
                self.spoiled(trace, counted);
            }
            None => self.log_own(Decision::Late(number)),
        }
    }
}

/// The world-change check.
#[cfg(feature = "sim")]
impl Shared {
    /// Has the reads of the job of `turn` judged by Core's records, which
    /// hold no job: what a job reads of the queue's jobs says what to do
    /// next, as whether to pump, and is no read of Core's records.
    fn judge_reads(&mut self, turn: &SharedTurn, judge: impl FnOnce(&mut Reads, &crate::Core)) {
        let mut reads = std::mem::take(&mut turn.borrow_mut().run.reads);
        judge(&mut reads, &self.core);
        turn.borrow_mut().run.reads = reads;
    }

    /// Counts a job's call, to fail a step that never ends.
    pub(in crate::machinery) fn count_call(&mut self) {
        self.calls = self.calls.saturating_add(1);
        // Once, since what the job holds may call as it is let go of.
        assert_ne!(self.calls, MOST_CALLS, "a step never ends");
    }

    /// Logs a decision the job of `turn` made at `at` after a wait, which
    /// is no first turn's ([`Cx::decide`]).
    pub(in crate::machinery) fn check_decided(
        &mut self,
        turn: &Turn,
        at: &'static std::panic::Location<'static>,
    ) {
        let point = turn.point();
        if point.is_some() {
            self.log_of(
                turn.trace(),
                Decision::Defect(Defect::DecidedLate(at, point)),
            );
        }
    }

    /// Logs what the job of `turn`, which acts, carried across its last
    /// wait.
    pub(in crate::machinery) fn log_carried(&mut self, turn: &mut Turn) {
        let (point, trace) = (turn.point(), turn.trace());
        for at in turn.run.reads.carried() {
            self.log_of(trace, Decision::Defect(Defect::Carried(at, point)));
        }
    }
}
