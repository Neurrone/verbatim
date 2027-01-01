//! A platform run on a thread of its own, as an outpost runs it.

use std::sync::mpsc::TryRecvError;
use std::sync::{Arc, mpsc};

use verbatim_reader_live::reader::platform::{WinApis, WinPlatform, end, worker};
use verbatim_reader_live::reader::worker::Lease;
use verbatim_reader_rules::arena::Names;
use verbatim_reader_rules::crew::WorkerId;
use verbatim_reader_rules::execute::Segment;
use verbatim_reader_rules::platform::{Abandoned, ReadsBy, Runs};
use verbatim_reader_rules::run::Run;
use verbatim_reader_rules::worker::Worker;
use verbatim_uia_rops::counting;
use verbatim_win32::threads::{MayBlock, Sta};
use verbatim_win32::wake::Wake;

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

/// A worker on a thread of its own where blocking is allowed, in a
/// single-threaded apartment, which answers its thread's messages while it
/// waits for a job, as a reader's does: the test's thread hands it
/// each job and waits for what it gave, and how many objects it keeps
/// after.
pub struct OnWorker {
    jobs: Option<mpsc::Sender<Given>>,
    /// Set after each job is sent and after `jobs` is dropped, as the
    /// product's channel is (`verbatim_reader_live::reader::worker::jobs`).
    wake: Arc<Wake>,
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
        let wake = Arc::new(Wake::new().expect("an event"));
        let woken = Arc::clone(&wake);
        let thread = MayBlock::spawn("verbatim-matrix-worker", move |may_block| {
            let sta = Sta::join().expect("the thread joins the apartment");
            // Held for the thread's life, so its calls are always made.
            let (_lease, leased) = Lease::new();
            let platform =
                worker(sta, Runs::Outpost(ReadsBy::Calls), leased, recorder).expect("a platform");
            let mut worker = Worker::new(WorkerId::mint(1), platform, may_block.clone());
            loop {
                let given = match received.try_recv() {
                    Ok(given) => given,
                    Err(TryRecvError::Disconnected) => break,
                    Err(TryRecvError::Empty) => {
                        woken.wait_answering_messages().expect("a wait");
                        continue;
                    }
                };
                match given {
                    Given::Kept(job, answer) => {
                        let outcome = job.run(&mut worker, Names::new());
                        let _ = answer.send((outcome, worker.kept()));
                    }
                    Given::Driven(run, mut drive, counted, answer) => {
                        if counted {
                            counting::start();
                        }
                        let outcome = worker.steps_by(run, &Names::new(), |platform, segment| {
                            drive(platform, segment)
                        });
                        let _ = answer.send((outcome.into(), counting::stop()));
                    }
                }
            }
            end(worker.end()).leave();
        });
        Self {
            jobs: Some(jobs),
            wake,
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
        self.give(Given::Kept(job, answer));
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
        self.give(Given::Driven(run, drive, counted, answer));
        answered.recv().expect("the worker answers")
    }

    fn give(&self, given: Given) {
        let jobs = self.jobs.as_ref().expect("held until dropped");
        jobs.send(given).expect("the worker runs");
        self.wake.set();
    }
}

impl Drop for OnWorker {
    fn drop(&mut self) {
        drop(self.jobs.take());
        self.wake.set();
        if let Some(thread) = self.thread.take()
            && thread.join().is_err()
            && !std::thread::panicking()
        {
            panic!("the worker's thread panicked");
        }
    }
}
