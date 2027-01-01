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

use super::started::Started;
use super::{Decision, Defect, Effect, PlanFault, Reducer, Shared, Tell};
use crate::machinery::commands_and_events::job_kinds::Kind;
use crate::machinery::commands_and_events::keys::KeyState;
use crate::machinery::commands_and_events::msaa_events;
use crate::machinery::commands_and_events::pump::PUMP_MAX_DELAY;
use crate::machinery::cx::{Cx, Worked};
use crate::machinery::jobs::failure::{GaveUp, KeyEffect};
use crate::machinery::jobs::queue::{
    self, Ahead, Arrival, Entry, Front, Outside, SharedTurn, Task, Turn, Waiting,
};
use crate::machinery::jobs::tickets::{Timed, after};
use crate::machinery::jobs::work::{Blocking, WorkAnswered};
use crate::machinery::processes::links::{Deliver, Halt, Owner, Posed};
use crate::machinery::processes::question_subject::{Reader, Thing};
#[cfg(feature = "sim")]
use crate::machinery::reads::Reads;
use verbatim_jobs::{EntryId, Idle, Out};

/// How many calls jobs may make in one step before the `sim` build takes it for
/// endless.
#[cfg(feature = "sim")]
const MOST_CALLS: u32 = 10_000;

/// What a question waits as, by its number, and what its withdrawal by a
/// command answers; `None` for a question no command withdraws.
pub(in crate::machinery) type WaitsFor<F> = (fn(RequestNumber) -> Outside, fn() -> Option<F>);

/// What runs next.
type Next = verbatim_jobs::Next<Waiting, Ahead, Front>;

impl Reducer {
    /// Runs jobs until the front one waits for something outside, or none
    /// is left.
    pub(super) fn run(&mut self) {
        loop {
            let mut shared = self.shared.borrow_mut();
            shared.take_notices();
            let (out, next) = match shared.next() {
                Ok(next) => next,
                // A command that waits ends a caret key's wait.
                Err(Idle::Waits) if shared.aborted() => continue,
                Err(Idle::Waits | Idle::Nothing) => return,
                Err(Idle::StillOut) => {
                    shared.log_own(Decision::Defect(Defect::OutOfTurn));
                    return;
                }
            };
            let front = match next {
                Next::GoesOn(front) => front,
                Next::Resumes { front, since } => {
                    shared.ran_others(&front, since);
                    front
                }
                Next::Starts(id, waiting) => {
                    shared.count_press(&waiting.arrival);
                    shared.start(&self.shared, id, waiting)
                }
                Next::StartsAhead(id, Ahead { job, cause, ready }) => {
                    let arrival = Arrival::other(job, cause);
                    let waiting = shared.core.queue.waiting(arrival, ready);
                    shared.start(&self.shared, id, waiting)
                }
                Next::Pumps(id) => {
                    let pump = shared.pump();
                    shared.start(&self.shared, id, pump)
                }
            };
            drop(shared);
            self.poll(out, front);
        }
    }

    /// Runs the front entry's job, which the poll holds, to its next wait or
    /// its end. One that ends goes with the state free, and before its
    /// turn, since what it holds may use its context.
    fn poll(&mut self, out: Out, mut front: Front) {
        #[cfg(feature = "sim")]
        self.shared
            .borrow_mut()
            .judge_reads(&front.turn, Reads::resumed);
        let mut context = Context::from_waker(Waker::noop());
        let polled = front.task.poll(&mut context);
        let ended = self.shared.borrow_mut().polled(out, front, polled);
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
    /// What runs next.
    fn next(&mut self) -> Result<(Out, Next), Idle> {
        let core = &mut self.core;
        let at = after(core.now, PUMP_MAX_DELAY);
        let timer = || core.timers.at(at, Timed::Pump);
        self.jobs.next(&mut core.queue.order, timer)
    }

    /// Counts the press of `arrival`, which starts, if it is a command's, as
    /// NVDA counts one as its script starts (`scriptHandler.py` 283 to 291).
    // TODO(port): a command pressed again while its own job is paused in
    // a pump passes its key and runs nothing, uncounted, as NVDA does not
    // run a script from within itself (`scriptHandler.py` 275 to 278);
    // built with the first command that pumps.
    fn count_press(&mut self, arrival: &Arrival) {
        if arrival.kind == Kind::Command {
            let timeout = self.core.settings.multi_press_timeout();
            self.core
                .presses
                .started(arrival.job.command(), self.core.now, timeout);
        }
    }

    /// The pump job's entry. It runs on the trace of the oldest event it will
    /// sort, or on one of its own with none left.
    fn pump(&mut self) -> Waiting {
        let oldest = self.core.queue.oldest_unsorted();
        let cause = oldest.unwrap_or_else(|| self.own_cause());
        let arrival = Arrival::other(msaa_events::Job::pump().into(), cause);
        self.core.queue.waiting(arrival, self.core.now)
    }

    /// Counts the time the job of `front` was paused, from `since`, in its
    /// figures.
    fn ran_others(&mut self, front: &Front, since: Time) {
        let counted = front.turn.borrow_mut().ran_others(since, self.core.now);
        let trace = front.turn.borrow().trace();
        self.spoiled(trace, counted);
    }

    /// Starts `waiting` as the entry `id`, its job with a context on `shared`.
    /// Every entry starts here and only once, so this is where it is told to
    /// have, ahead of every effect of its job's.
    fn start(&mut self, shared: &Rc<RefCell<Self>>, id: EntryId, waiting: Waiting) -> Front {
        let about = waiting.arrival.job.about();
        let (turn, job) = Turn::started(id, waiting, self.core.now);
        self.effects.push(Effect::Tell(Tell::Started(Started {
            trace: turn.trace(),
            at: turn.ran,
            job: turn.job,
            about,
        })));
        let turn = Rc::new(RefCell::new(turn));
        let cx = Cx::new(Rc::clone(shared), Rc::clone(&turn));
        // A job is run on its first poll.
        let task = Task::new(Box::pin(async move { job.run(cx).await }));
        Front { task, turn }
    }

    /// Says how the poll of `front` ended, as `polled` says. One that ended, or
    /// that waits for nothing of its context's and so can never go on, is given
    /// back to be let go of.
    fn polled(
        &mut self,
        out: Out,
        front: Front,
        polled: Poll<Result<(), GaveUp>>,
    ) -> Option<Front> {
        if let Poll::Ready(ended) = polled {
            if let Err(why) = ended {
                self.gave_up(&front.turn.borrow(), why);
            }
            self.jobs.ended(&mut self.core.queue.order, out);
            return Some(front);
        }
        #[cfg(feature = "sim")]
        self.judge_reads(&front.turn, Reads::stopped);
        let now = self.core.now;
        let order = &mut self.core.queue.order;
        let stray = self.jobs.stopped(order, out, front, now)?;
        let trace = stray.turn.borrow().trace();
        self.log_of(trace, Decision::Defect(Defect::StrayWait));
        Some(stray)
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

    // The running job's waits, each told to the jobs while it is out.

    /// What the jobs gave for what the job of `turn` `asked` of them, unless
    /// they refused it, as it was not that job's turn.
    pub(in crate::machinery) fn in_turn<T, R>(
        &mut self,
        turn: &SharedTurn,
        asked: Result<T, R>,
    ) -> Option<T> {
        if asked.is_err() {
            let trace = turn.borrow().trace();
            self.log_of(trace, Decision::Defect(Defect::OutOfTurn));
        }
        asked.ok()
    }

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
        turn.borrow_mut().at = Some(at);
        let asked = self.jobs.waits_on(waits(number), self.core.now);
        let Some(began) = self.in_turn(turn, asked) else {
            return;
        };
        let due = after(began, HANDLING_DEADLINE);
        self.ask_at(turn, about.reader, number, posed, due);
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
        let waits: WaitsFor<KeyEffect> = (Outside::CaretPass, || Some(KeyEffect::Withdrawn));
        self.ask_front(turn, at, about, question, answer, waits);
    }

    /// Begins `work` for the job of `turn`, which waits at `at` for what
    /// `deliver` hands it.
    pub(in crate::machinery) fn begin_work(
        &mut self,
        turn: &SharedTurn,
        at: &'static Location<'static>,
        work: impl Blocking,
        deliver: Worked,
    ) {
        let number = self.core.mint();
        let trace = {
            let mut turn = turn.borrow_mut();
            turn.at = Some(at);
            turn.trace()
        };
        let on = Outside::Work(number, deliver);
        let asked = self.jobs.waits(on, self.core.now);
        if self.in_turn(turn, asked).is_some() {
            self.effects.push(work.asked(number, trace));
        }
    }

    /// Asks for the job of `turn`, unless its chain's due time has passed
    /// or it is a caret pass's and a command waits already.
    fn ask_at(
        &mut self,
        turn: &SharedTurn,
        reader: Reader,
        number: RequestNumber,
        posed: Posed<Deliver<()>>,
        due: Time,
    ) {
        let trace = turn.borrow().trace();
        let why = if let Some(number) = self.withdrawn() {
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
        self.answered(number);
    }

    /// The caret pass's ask the front waits for, or is about to, when a command
    /// waits to withdraw it: only a command ends a pass's ask at once; a focus
    /// or a desktop switch is seen at the next pass, as NVDA's caret wait sees it
    /// (`editableText.py` 94 to 98).
    fn withdrawn(&self) -> Option<RequestNumber> {
        let Some((Outside::CaretPass(number), _)) = self.jobs.awaited() else {
            return None;
        };
        queue::command_waits(&self.jobs).then_some(*number)
    }

    /// Withdraws the front entry's caret pass's ask if a command waits;
    /// whether it did. It runs between polls.
    fn aborted(&mut self) -> bool {
        let front = self.jobs.front();
        let trace = front.map(|front| front.turn.borrow().trace());
        let Some((number, trace)) = self.withdrawn().zip(trace) else {
            return false;
        };
        self.log_of(trace, Decision::Aborted(number));
        self.withdraw(number, CancelReason::Withdrawn, Halt::Withdrawn);
        true
    }

    /// Request `number` has its one ending: the front, if it waits for it, can
    /// go on, its chain kept for its next request.
    pub(super) fn answered(&mut self, number: RequestNumber) {
        let its = |on: &Outside, _| on.request() == Some(number);
        let _ = self.jobs.end_wait(its, Outside::is_of_a_chain);
    }

    /// Ends what the front waits for between polls, if `which`, given it and
    /// when it began, says so: both, and its turn.
    pub(super) fn end_front_wait(
        &mut self,
        which: impl FnOnce(&Outside, Time) -> bool,
    ) -> Option<(Outside, Time, SharedTurn)> {
        let turn = Rc::clone(&self.jobs.front()?.turn);
        let (on, began) = self.jobs.end_wait(which, Outside::is_of_a_chain)?;
        Some((on, began, turn))
    }

    /// Blocking work `number` ended. It is an input, taken between polls,
    /// which can come with no job running or with another awaiting: that is
    /// logged as late.
    pub(super) fn worked(&mut self, answered: WorkAnswered) {
        let (number, done) = answered.into_parts();
        let its = |on: &Outside, _| matches!(on, Outside::Work(awaited, _) if *awaited == number);
        match self.end_front_wait(its) {
            Some((Outside::Work(_, deliver), began, turn)) => {
                let counted = turn.borrow_mut().worked(began, self.core.now);
                let trace = turn.borrow().trace();
                deliver(Ok(done));
                self.spoiled(trace, counted);
            }
            Some(_) | None => self.log_own(Decision::Late(number)),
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
        let mut reads = std::mem::take(&mut turn.borrow_mut().reads);
        judge(&mut reads, &self.core);
        turn.borrow_mut().reads = reads;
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
        for at in turn.reads.carried() {
            self.log_of(trace, Decision::Defect(Defect::Carried(at, point)));
        }
    }
}
