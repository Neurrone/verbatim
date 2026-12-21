//! A worker's thread: it runs the jobs the root gives it, one at a time,
//! over its own `WinPlatform`, and makes no further call into an
//! application once the root abandons it.
//!
//! Each job runs under `catching` (containment's design, section 1.3): a
//! panic in one answers `Done::Panicked`, its one word for that job, and the
//! worker then takes nothing but its end ([`await_end`]), after which it
//! drops its arena on its own thread and leaves the apartment, as at any
//! end.
//!
//! Its loop holds its thread's own turns, made once as the thread starts,
//! which take each message it is sent; a job's own clock reads are calls
//! inside that input.
//!
//! Its outgoing COM calls may be cancelled from the main thread, which
//! cancels the call of an abandoned worker and of every worker at the
//! clean end ([`cancel`]).
//!
//! At a [`Posted::Checkpoint`] item, between two jobs, it writes its part
//! (`docs/design/trace.md`, "3. Checkpoints"), its call caches with it;
//! the item is unstamped, so the part's line is its only trace. An item
//! queued behind its end is dropped with its channel, unwritten.

use std::sync::mpsc::Receiver;

use verbatim_log::{self as log, Category, SpanKind};
use verbatim_protocol::peer::{Time, Worked};

use verbatim_reader_rules_rewrite::arena::Names;
use verbatim_reader_rules_rewrite::crew::WorkerId;

pub use crate::{Lease, Leased};
use verbatim_reader_rules_rewrite::worker::{Job, Outcome, Worker};
use verbatim_recording::line::{Json, PartName};
use verbatim_recording::recorder::{Carrier, Parts as _, Recorder, Stamped, carrier};
use verbatim_win32::threads::{MayBlock, Mta};
use verbatim_windows_calls::api::{LiveTurns, Turn};

use verbatim_process::panics::catching;
use verbatim_reader_rules_rewrite::platform::Runs;

use crate::System;
use crate::reader::platform::{Element, WinApis};
use crate::reader::shell::Served;
use cancel::WorkerThread;

pub mod cancel;

/// A turn of a thread of a reader's, by which it hands on what it tells.
pub type InTurn<'t> = Turn<'t, LiveTurns<System>>;

/// What a worker tells the root of a job, in the job's turn.
#[expect(
    clippy::large_enum_variant,
    reason = "each is made once a job, and moved into the inbox's item"
)]
#[derive(Debug)]
pub enum Done<R: Served> {
    /// A job's outcome, and its figures: when it began on the run's clock,
    /// how long it ran and its calls (ADR 0011, "Logging and latency").
    Ran(Outcome<Element, R>, Worked),
    /// Its job panicked: its last word, after which it takes only its end.
    Panicked,
}

/// How a worker's jobs ended ([`serve`]).
enum JobsEnded {
    /// At its end, or at its channel's close.
    Ended,
    /// At a panic in a job, which the root was told of, its thread's turns
    /// given back for the takes that follow it.
    Panicked(LiveTurns<System>),
}

/// What the root sends a worker, stamped by the root's `send` line.
#[derive(Debug, serde::Serialize)]
#[serde(bound = "")]
pub enum ToWorker<R: Served> {
    /// A job, with the elements lent for it.
    Job(
        Job<Element, R>,
        #[serde(serialize_with = "verbatim_reader_rules_rewrite::arena::names_as_pairs")]
        Names<Element>,
    ),
    /// The end, with the outcome the root lets go of here.
    End(Outcome<Element, R>),
}

/// What a worker's channel carries: the root's messages, each stamped by
/// its `send` line, and the shell's unstamped checkpoint items.
#[derive(Debug)]
pub enum Posted<R: Served> {
    /// A message of the root's, boxed so that an item is a word.
    Stamped(Box<Stamped<ToWorker<R>>>),
    /// The shell's item, posted after the root's part: the worker writes
    /// its own, between jobs. It writes no `send` or `take` line, and the
    /// replay never makes one.
    Checkpoint,
}

/// Starts worker `id`'s thread, which runs each job it is sent, with its
/// `runs`, and gives its outcome to `done`, in the job's turn, until its end
/// or its channel's close; one that cannot start tells `unstarted` why, its
/// first and only word, by what it writes by before its first turn. It makes
/// its calls only while
/// `leased`'s lease is held.
///
/// # Errors
///
/// When the thread cannot be started, or its id read.
pub fn spawn<R: Served>(
    id: WorkerId,
    runs: Runs,
    leased: Leased,
    jobs: Receiver<Posted<R>>,
    (done, unstarted): (
        impl Fn(WorkerId, Done<R>, &InTurn<'_>) + Send + 'static,
        impl FnOnce(WorkerId, String, &Carrier<carrier::Start>) + Send + 'static,
    ),
    recorder: &'static Recorder,
) -> std::io::Result<WorkerThread> {
    let name = format!("verbatim-worker-{}", id.get());
    let join = MayBlock::spawn(name, move |may_block| {
        run(
            id,
            (runs, leased),
            &jobs,
            (&done, unstarted),
            may_block,
            recorder,
        );
    })?;
    WorkerThread::new(join)
}

/// The worker's thread. One that cannot join UI Automation tells the root
/// so as its first word, and the shell ends the reader with `StartFailed`.
fn run<R: Served>(
    id: WorkerId,
    (runs, leased): (Runs, Leased),
    jobs: &Receiver<Posted<R>>,
    (done, unstarted): (
        &impl Fn(WorkerId, Done<R>, &InTurn<'_>),
        impl FnOnce(WorkerId, String, &Carrier<carrier::Start>),
    ),
    may_block: &MayBlock,
    recorder: &'static Recorder,
) {
    let start = Carrier::of(recorder);
    let platform =
        Mta::join().and_then(|mta| crate::reader::platform::worker(mta, runs, leased, recorder));
    let platform = match platform {
        Ok(platform) => platform,
        Err(error) => return unstarted(id, error.to_string(), &start),
    };
    let turns = match LiveTurns::of_thread(System, start) {
        Ok(turns) => turns,
        Err(start) => {
            let error = "the worker's turns are open already".to_owned();
            return unstarted(id, error, &start);
        }
    };
    let mut worker = Worker::new(id, platform, may_block.clone());
    match serve(id, &mut worker, jobs, done, (may_block, recorder, turns)) {
        JobsEnded::Ended => {}
        JobsEnded::Panicked(turns) => await_end(jobs, may_block, turns),
    }
    // Its objects are let go here, before it leaves the apartment.
    let mta = crate::reader::platform::end(worker.end());
    mta.leave();
}

/// Runs each job `jobs` sends, under `catching`, giving `done` its
/// outcome, until its end, its channel's close or a panic, which `done` is
/// told of.
fn serve<R: Served>(
    id: WorkerId,
    worker: &mut Worker<WinApis>,
    jobs: &Receiver<Posted<R>>,
    done: &impl Fn(WorkerId, Done<R>, &InTurn<'_>),
    (may_block, recorder, mut turns): (&MayBlock, &'static Recorder, LiveTurns<System>),
) -> JobsEnded {
    while let Ok(posted) = jobs.recv() {
        let message = match posted {
            Posted::Stamped(message) => *message,
            Posted::Checkpoint => {
                checkpoint(id, worker, recorder);
                continue;
            }
        };
        let Ok((message, turn)) = Turn::start(&mut turns, message);
        match message {
            ToWorker::Job(job, names) => {
                // The job's figures are the root's input: each clock
                // reading is recorded, and its calls are those its
                // platform's gate let through, which the replay counts
                // alike.
                let trace = job.trace();
                let ran = catching("a reader's worker job", || {
                    log::under(SpanKind::Job, trace, || {
                        #[cfg(test)]
                        assert!(
                            !verbatim_faults::hit(
                                verbatim_faults::Fault::ReaderJobPanics,
                                &id.get()
                            ),
                            "a reader's worker job panics at its fault point"
                        );
                        let Ok(began) = worker.platform.now();
                        let outcome = worker.run(job, names);
                        let Ok(ended) = worker.platform.now();
                        let counts = worker.platform.take_counts();
                        log::debug!(Category::Processes, worker = id.get(), ?counts, "a job ran");
                        (outcome, [began, ended], counts)
                    })
                });
                let (outcome, [began, ended], counts) = match ran {
                    Ok(ran) => ran,
                    Err(panicked) => {
                        log::defect!(
                            Category::Processes,
                            worker = id.get(),
                            edge = panicked.edge,
                            message = panicked.message(),
                            "a worker's job panicked"
                        );
                        done(id, Done::Panicked, &turn);
                        return JobsEnded::Panicked(turns);
                    }
                };
                let figures = timed(began, ended, counts.total());
                done(id, Done::Ran(outcome, figures), &turn);
            }
            // What the root lets go of is released here, off its thread.
            ToWorker::End(outcome) => {
                outcome.let_go(may_block);
                return JobsEnded::Ended;
            }
        }
    }
    JobsEnded::Ended
}

/// After a panic: takes nothing but the worker's end, which the root sends
/// once it has retired the worker. A job sent meanwhile is a defect, let go
/// here, on this thread, which may block.
fn await_end<R: Served>(
    jobs: &Receiver<Posted<R>>,
    may_block: &MayBlock,
    mut turns: LiveTurns<System>,
) {
    while let Ok(posted) = jobs.recv() {
        let message = match posted {
            Posted::Stamped(message) => *message,
            // The shell posts an item only to a worker at a post, idle at
            // a quiet turn, and the turn that takes a panic ends the
            // worker, so it holds no post: an item here is a defect. Its
            // state is not trusted after the unwind, so it writes no part.
            Posted::Checkpoint => {
                log::defect!(
                    Category::Processes,
                    "a checkpoint item reached a worker whose job panicked; it writes no part"
                );
                continue;
            }
        };
        let Ok((message, _turn)) = Turn::start(&mut turns, message);
        match message {
            ToWorker::Job(job, names) => {
                log::defect!(
                    Category::Processes,
                    "a job was sent to a worker whose job panicked; it is let go"
                );
                drop((job, names));
            }
            ToWorker::End(outcome) => {
                outcome.let_go(may_block);
                return;
            }
        }
    }
}

/// Writes worker `id`'s part; a part that could not be saved is a defect,
/// logged, and its checkpoint is left not whole.
fn checkpoint(id: WorkerId, worker: &Worker<WinApis>, recorder: &'static Recorder) {
    let state = worker
        .checkpoint()
        .map_err(|unsaved| unsaved.to_string())
        .and_then(|saved| {
            Json::parse(saved.as_str().as_bytes()).map_err(|error| error.to_string())
        });
    match state {
        Ok(state) => {
            let name = PartName::Worker { worker: id.get() };
            // A lost line leaves the checkpoint not whole, which the
            // loader tells.
            let _written = Carrier::<carrier::Part>::of(recorder).part(name, state);
        }
        Err(why) => {
            log::defect!(
                Category::Processes,
                worker = id.get(),
                why,
                "a worker's part was not written"
            );
        }
    }
}

/// A job's figures from two readings of the run's clock on this thread,
/// which is monotonic, so the second is never the earlier.
#[expect(
    clippy::expect_used,
    reason = "the run's clock is the performance counter, which never goes back (Microsoft's \
              QueryPerformanceCounter documentation), and its reading saturates at its last value"
)]
fn timed(began: Time, ended: Time, calls: u32) -> Worked {
    Worked::between(began, ended, calls).expect("the run's clock never goes back")
}

#[cfg(test)]
mod tests;
