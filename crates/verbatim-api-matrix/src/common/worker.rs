//! A platform run on a thread of its own, as an outpost runs it.

use std::sync::mpsc;

use verbatim_live::reader::platform::{WinApis, WinPlatform, end, worker};
use verbatim_live::reader::worker::Lease;
use verbatim_reader_rules_rewrite::arena::Names;
use verbatim_reader_rules_rewrite::crew::WorkerId;
use verbatim_reader_rules_rewrite::execute::Segment;
use verbatim_reader_rules_rewrite::platform::{Abandoned, ReadsBy, Runs};
use verbatim_reader_rules_rewrite::run::Run;
use verbatim_reader_rules_rewrite::worker::Worker;
use verbatim_uia_rops::counting;
use verbatim_win32::threads::{MayBlock, Mta};

use super::{Job, Outcome};

/// A job given to an [`OnWorker`], with the way what it gave comes back.
enum Given {
    /// A job whose outcome and the count of objects kept after come back.
    Kept(Job, mpsc::Sender<(Outcome, usize)>),
    /// A batch's steps, each segment answered by its driver in place of
    /// the platform's choice, with the worker's thread counting the
    /// instructions of each program it runs (`verbatim_uia_rops::counting`,
    /// which counts per thread): its outcome and those counts come back.
    Driven(Run, Driver, bool, mpsc::Sender<(Outcome, Vec<Option<u32>>)>),
}

/// What answers each segment of a driven batch ([`OnWorker::run_driven`]).
pub type Driver =
    Box<dyn for<'a> FnMut(&mut WinPlatform, Segment<'a, WinApis>) -> Result<(), Abandoned> + Send>;

/// A worker on a thread of its own where blocking is allowed, in the
/// multithreaded apartment, as a reader's are: the test's thread hands it
/// each job and waits for what it gave, and how many objects it keeps
/// after.
pub struct OnWorker {
    jobs: Option<mpsc::Sender<Given>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl OnWorker {
    /// A worker that keeps nothing yet, running its steps by plain calls,
    /// as an outpost's worker does under `--classic-uia`, its calls
    /// written to `recorder`.
    ///
    /// # Panics
    ///
    /// When its thread cannot start or join the apartment.
    pub fn start(recorder: &'static verbatim_recording::recorder::Recorder) -> Self {
        let (jobs, received) = mpsc::channel::<Given>();
        let thread = MayBlock::spawn("verbatim-matrix-worker", move |may_block| {
            let mta = Mta::join().expect("the thread joins the apartment");
            // Held for the thread's life, so its calls are always made.
            let (_lease, leased) = Lease::new();
            let platform =
                worker(mta, Runs::Outpost(ReadsBy::Calls), leased, recorder).expect("a platform");
            let mut worker = Worker::new(WorkerId::mint(1), platform, may_block.clone());
            while let Ok(given) = received.recv() {
                match given {
                    Given::Kept(job, answer) => {
                        let outcome = worker.run(job, Names::new());
                        let _ = answer.send((outcome, worker.kept()));
                    }
                    Given::Driven(run, mut drive, counted, answer) => {
                        if counted {
                            counting::start();
                        }
                        let outcome = worker.steps_by(run, Names::new(), |platform, segment| {
                            drive(platform, segment)
                        });
                        let _ = answer.send((outcome, counting::stop()));
                    }
                }
            }
            end(worker.end()).leave();
        });
        Self {
            jobs: Some(jobs),
            thread: Some(thread.expect("the worker's thread")),
        }
    }

    /// Runs `job` on the worker, and says what it gave and how many
    /// objects the worker keeps after.
    ///
    /// # Panics
    ///
    /// When the worker's thread has ended.
    pub fn run(&self, job: Job) -> (Outcome, usize) {
        let (answer, answered) = mpsc::channel();
        let jobs = self.jobs.as_ref().expect("held until dropped");
        jobs.send(Given::Kept(job, answer))
            .expect("the worker runs");
        answered.recv().expect("the worker answers")
    }

    /// Runs `run`'s steps on the worker, each segment answered by `drive`,
    /// with its thread counting the instructions of each program the job
    /// runs, and says what it gave and, in order, each program's count
    /// (`verbatim_uia_rops::counting::stop`).
    ///
    /// # Panics
    ///
    /// When the worker's thread has ended.
    pub fn run_driven(&self, run: Run, drive: Driver) -> (Outcome, Vec<Option<u32>>) {
        self.drive(run, drive, true)
    }

    /// As [`Self::run_driven`], counting nothing, which doubles what a program
    /// executes: for long programs, and for times.
    ///
    /// # Panics
    ///
    /// When the worker's thread has ended.
    pub fn run_uncounted(&self, run: Run, drive: Driver) -> Outcome {
        self.drive(run, drive, false).0
    }

    fn drive(&self, run: Run, drive: Driver, counted: bool) -> (Outcome, Vec<Option<u32>>) {
        let (answer, answered) = mpsc::channel();
        let jobs = self.jobs.as_ref().expect("held until dropped");
        jobs.send(Given::Driven(run, drive, counted, answer))
            .expect("the worker runs");
        answered.recv().expect("the worker answers")
    }
}

impl Drop for OnWorker {
    fn drop(&mut self) {
        drop(self.jobs.take());
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
            && !std::thread::panicking()
        {
            panic!("the worker's thread panicked");
        }
    }
}
