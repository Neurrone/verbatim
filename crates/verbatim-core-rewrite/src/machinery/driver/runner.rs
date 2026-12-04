//! The step-runner: polls the queue's jobs, one at a time, and judges what
//! ends the front one's wait.

use std::task::{Context, Poll, Waker};

use verbatim_model::HANDLING_DEADLINE;
use verbatim_model::peer::batch::Op;
use verbatim_model::peer::{AbortedBy, CancelReason, EndReason, RequestNumber, Time, Unanswered};

use super::{Decision, Defect, Driver, Effect};
use crate::features;
use crate::machinery::cx::{Cx, Wanted};
#[cfg(feature = "sim")]
use crate::machinery::kinds::Kind;
use crate::machinery::links::{Owner, Peer, Posed};
use crate::machinery::queue::{Entry, Front, Resume, Run, Waits, Work};
#[cfg(feature = "sim")]
use crate::machinery::reads::Reads;
use crate::machinery::turn::{Turn, after};
use crate::machinery::work::WorkDone;

/// How often jobs may go on in one step before the simulator takes it for
/// endless.
#[cfg(feature = "sim")]
const MOST_RUN: u32 = 10_000;

impl Driver {
    /// Runs jobs until the front one waits for something outside, or none
    /// is left.
    pub(super) fn run(&mut self) {
        #[cfg(feature = "sim")]
        let mut times = 0..MOST_RUN;
        loop {
            #[cfg(feature = "sim")]
            assert!(times.next().is_some(), "a step never ends");
            self.take_notices();
            let front = self.core.queue.front();
            let ran = match front.map(|front| &front.run.waits) {
                Some(Waits::Nothing) => {
                    self.poll();
                    true
                }
                Some(_) => self.aborted(),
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
        let job = match &next.work {
            Work::Job(job) => job.name(),
            Work::Wake(_) => "wake",
        };
        self.core.queue.begin(Front {
            fence: next.fence,
            key: next.key,
            job,
            at: None,
            run: Run {
                future: match next.work {
                    Work::Job(job) => job.run(cx),
                    Work::Wake(wake) => features::wake(wake, cx),
                },
                waits: Waits::Nothing,
                began: None,
                #[cfg(feature = "sim")]
                reads: crate::machinery::reads::Reads::default(),
            },
        });
        true
    }

    /// Runs the front job to its next wait, and does what it wants there.
    fn poll(&mut self) {
        #[cfg(feature = "sim")]
        self.judge_reads(Reads::resumed);
        self.poll_front();
        #[cfg(feature = "sim")]
        self.judge_reads(Reads::stopped);
    }

    fn poll_front(&mut self) {
        let Some(front) = self.core.queue.front_mut() else {
            return;
        };
        let mut context = Context::from_waker(Waker::noop());
        if let Poll::Ready(_ended) = front.run.future.as_mut().poll(&mut context) {
            self.core.queue.end_front();
            return;
        }
        let wanted = self.wanted.1.try_recv();
        // What the job let go of is ended before what it asks next.
        self.take_notices();
        let Some(front) = self.core.queue.front_mut() else {
            return;
        };
        #[cfg(feature = "sim")]
        if let Ok(wanted) = &wanted {
            self.effects.extend(carried(front, wanted));
        }
        match wanted {
            #[cfg(feature = "sim")]
            Ok(Wanted::Read(read)) => {
                let read = read(&self.core);
                self.judge_reads(|reads, core| reads.made(read, core));
            }
            Ok(Wanted::Access(access)) => {
                let mut turn = Turn::new(&mut self.core);
                access(&mut turn);
                let emitted = turn.emitted;
                self.emit(emitted);
            }
            Ok(Wanted::Ask(at, peer, pose)) => {
                front.at = Some(at);
                let began = *front.run.began.get_or_insert(self.core.now);
                let due = after(began, HANDLING_DEADLINE);
                let (number, opens) = (self.core.mint(), self.core.mint());
                let posed = pose((number, opens), self.core.timers.drops());
                let mut steps = posed.steps.iter();
                let watches = steps.any(|step| matches!(step.op, Op::WaitForCaret(_)));
                if let Some(front) = self.core.queue.front_mut() {
                    front.run.waits = if watches {
                        Waits::CaretWatch(number)
                    } else {
                        Waits::Answer(number)
                    };
                }
                self.ask_at(peer, posed, due);
            }
            Ok(Wanted::Pending(at, resume)) => {
                front.at = Some(at);
                front.run.began = None;
                #[cfg(feature = "sim")]
                self.before_pause();
                self.core.queue.pause(Resume(resume));
            }
            Ok(Wanted::Work(at, work, deliver)) => {
                front.at = Some(at);
                front.run.began = Some(self.core.now);
                let number = self.core.mint();
                if let Some(front) = self.core.queue.front_mut() {
                    front.run.waits = Waits::Work(number, deliver);
                }
                let not_after = after(self.core.now, HANDLING_DEADLINE);
                self.effects.push(Effect::Work(number, work, not_after));
            }
            Err(_) => {
                self.log(Decision::Defect(Defect::StrayWait));
                self.core.queue.end_front();
            }
        }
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
impl Driver {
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
}

/// Logs what `front` carried across its last wait, if `wanted` acts on it.
#[cfg(feature = "sim")]
fn carried(front: &mut Front, wanted: &Wanted) -> Vec<Effect> {
    if matches!(wanted, Wanted::Read(_) | Wanted::Pending(..)) {
        return Vec::new();
    }
    let carried = front.run.reads.carried().into_iter();
    let defects = carried.map(|at| Defect::Carried(at, front.point()));
    defects
        .map(|defect| Effect::Log(Decision::Defect(defect)))
        .collect()
}
