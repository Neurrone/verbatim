//! A worker's thread: it runs the jobs the root gives it, one at a time,
//! over its own `WinPlatform`, and makes no further call into an
//! application once the root abandons it (`books/dev/src/reference/crates/verbatim-reader-windows.md`,
//! "Workers").

use std::sync::mpsc::Receiver;
use std::sync::{Arc, Weak};
use std::thread::JoinHandle;

use verbatim_model::peer::{Time, Worked};
use verbatim_process::clock;

use verbatim_reader_rules_rewrite::arena::Names;
use verbatim_reader_rules_rewrite::crew::WorkerId;

use verbatim_reader_rules_rewrite::worker::{Job, Outcome, Worker};
use verbatim_recording::recorder::Stamped;
use verbatim_win32::calls::{self, Charge};
use verbatim_win32::threads::{MayBlock, Mta};

use crate::platform::{Element, Programs, WinPlatform};
use crate::shell::Served;

/// The root's hold on a worker: while the root keeps it, the worker's calls
/// are made; once the root drops it, at the worker's abandonment or end,
/// every call the worker would make is refused, and not made.
#[derive(Debug)]
pub struct Lease {
    _held: Arc<()>,
}

impl Lease {
    /// A new lease, and the worker's view of it.
    #[must_use]
    pub fn new() -> (Self, Leased) {
        let lease = Arc::new(());
        let leased = Leased(Arc::downgrade(&lease));
        (Self { _held: lease }, leased)
    }
}

/// A worker's view of its lease, which its thread's call gate consults
/// before each call (`verbatim_win32::calls`).
#[derive(Debug)]
pub struct Leased(Weak<()>);

impl Charge for Leased {
    fn is_dead(&self) -> bool {
        self.0.strong_count() == 0
    }
}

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
/// `programs`, and gives its outcome to `done`, until its end; one that
/// cannot start gives `done` that alone. It makes its calls only while
/// `leased`'s lease is held.
///
/// # Errors
///
/// When the thread cannot be started.
pub fn spawn<R: Served, M: Programs + Send + 'static>(
    id: WorkerId,
    programs: M,
    leased: Leased,
    jobs: Receiver<Stamped<ToWorker<R>>>,
    done: impl Fn(WorkerId, Done<R>) + Send + 'static,
) -> std::io::Result<JoinHandle<()>> {
    let name = format!("verbatim-worker-{}", id.get());
    MayBlock::spawn(name, move |may_block| {
        run(id, programs, leased, &jobs, &done, may_block);
    })
}

/// The worker's thread. One that cannot join UI Automation tells the root
/// so as its first word, and the shell ends the reader with `StartFailed`
/// (`docs/design/protocol.md`, change 6).
fn run<R: Served, M: Programs>(
    id: WorkerId,
    programs: M,
    leased: Leased,
    jobs: &Receiver<Stamped<ToWorker<R>>>,
    done: &impl Fn(WorkerId, Done<R>),
    may_block: &MayBlock,
) {
    let platform = Mta::join().and_then(|mta| WinPlatform::new(mta, programs));
    let platform = match platform {
        Ok(platform) => platform,
        Err(error) => {
            done(id, Done::Unstarted(error.to_string()));
            return;
        }
    };
    calls::install(Arc::new(leased));
    let mut worker = Worker::new(id, platform, may_block.clone());
    while let Ok(message) = jobs.recv() {
        match verbatim_recording::recorder::get().take(message) {
            ToWorker::Job(job, names) => {
                // The job's figures are the root's input, so each reading
                // is recorded (`docs/design/recording.md`, section 3.1).
                let recorder = verbatim_recording::recorder::get();
                let began = Time(recorder.now(clock::now_us));
                let outcome = worker.run(job, names);
                let ended = Time(recorder.now(clock::now_us));
                let counts = calls::take();
                tracing::trace!(worker = id.get(), ?counts, "a job ran");
                let total = recorder.call(
                    "counted calls",
                    Vec::new,
                    || counts.total(),
                    |total| verbatim_recording::raw::Raw::Uint(u64::from(*total)),
                );
                let figures = timed(began, ended, total);
                done(id, Done::Ran(outcome, figures));
            }
            // What the root lets go of is released here, off its thread.
            ToWorker::End(outcome) => {
                outcome.let_go(may_block);
                break;
            }
        }
    }
    // Its objects are let go here, as the gate lets a release through, then
    // the thread's own UI Automation objects, before it leaves the
    // apartment.
    let mta = worker.end().end();
    calls::uninstall();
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
