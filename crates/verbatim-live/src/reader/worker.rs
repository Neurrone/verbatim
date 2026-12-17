//! A worker's thread: it runs the jobs the root gives it, one at a time,
//! over its own `WinPlatform`, and makes no further call into an
//! application once the root abandons it (`books/dev/src/reference/crates/verbatim-reader-windows.md`,
//! "Workers").

use std::sync::mpsc::Receiver;
use std::thread::JoinHandle;

use verbatim_log::{self as log, Category, SpanKind};
use verbatim_protocol::peer::{Time, Worked};

use verbatim_reader_rules_rewrite::arena::Names;
use verbatim_reader_rules_rewrite::crew::WorkerId;

pub use crate::{Lease, Leased};
use verbatim_reader_rules_rewrite::worker::{Job, Outcome, Worker};
use verbatim_recording::recorder::{Recorder, Stamped};
use verbatim_win32::threads::{MayBlock, Mta};

use verbatim_reader_rules_rewrite::platform::Runs;

use crate::reader::platform::Element;
use crate::reader::shell::Served;

/// What a worker tells the root.
#[derive(Debug)]
pub enum Done<R: Served> {
    /// A job's outcome, and its figures: when it began on the run's clock,
    /// how long it ran and its calls (`docs/design/logging-latency.md`,
    /// section 5).
    Ran(Outcome<Element, R>, Worked),
    /// The worker could not start, with why: its first and only word, after
    /// which its thread ends.
    Unstarted(String),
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

/// Starts worker `id`'s thread, which runs each job it is sent, with its
/// `runs`, and gives its outcome to `done`, until its end; one that
/// cannot start gives `done` that alone. It makes its calls only while
/// `leased`'s lease is held.
///
/// # Errors
///
/// When the thread cannot be started.
pub fn spawn<R: Served>(
    id: WorkerId,
    runs: Runs,
    leased: Leased,
    jobs: Receiver<Stamped<ToWorker<R>>>,
    done: impl Fn(WorkerId, Done<R>) + Send + 'static,
    recorder: &'static Recorder,
) -> std::io::Result<JoinHandle<()>> {
    let name = format!("verbatim-worker-{}", id.get());
    MayBlock::spawn(name, move |may_block| {
        run(id, (runs, leased), &jobs, &done, may_block, recorder);
    })
}

/// The worker's thread. One that cannot join UI Automation tells the root
/// so as its first word, and the shell ends the reader with `StartFailed`
/// (`docs/design/protocol.md`, change 6).
fn run<R: Served>(
    id: WorkerId,
    (runs, leased): (Runs, Leased),
    jobs: &Receiver<Stamped<ToWorker<R>>>,
    done: &impl Fn(WorkerId, Done<R>),
    may_block: &MayBlock,
    recorder: &'static Recorder,
) {
    let platform =
        Mta::join().and_then(|mta| crate::reader::platform::worker(mta, runs, leased, recorder));
    let platform = match platform {
        Ok(platform) => platform,
        Err(error) => {
            done(id, Done::Unstarted(error.to_string()));
            return;
        }
    };
    let mut worker = Worker::new(id, platform, may_block.clone());
    while let Ok(message) = jobs.recv() {
        match recorder.take(message) {
            ToWorker::Job(job, names) => {
                // The job's figures are the root's input: each clock
                // reading is recorded, and its calls are those its
                // platform's gate let through, which the replay counts
                // alike (`docs/design/recording.md`, "The call gate and
                // the call counts").
                let trace = job.trace();
                let (outcome, [began, ended], counts) = log::under(SpanKind::Job, trace, || {
                    let began = worker.platform.now();
                    let outcome = worker.run(job, names);
                    let ended = worker.platform.now();
                    let counts = worker.platform.take_counts();
                    log::debug!(Category::Processes, worker = id.get(), ?counts, "a job ran");
                    (outcome, [began, ended], counts)
                });
                let figures = timed(began, ended, counts.total());
                done(id, Done::Ran(outcome, figures));
            }
            // What the root lets go of is released here, off its thread.
            ToWorker::End(outcome) => {
                outcome.let_go(may_block);
                break;
            }
        }
    }
    // Its objects are let go here, then the thread's own UI Automation objects, before it leaves the
    // apartment.
    let mta = crate::reader::platform::end(worker.end());
    verbatim_uia::release_thread_state();
    mta.leave();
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
