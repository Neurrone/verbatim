//! A worker's thread: it runs the jobs the root gives it, one at a time,
//! over its own `WinPlatform`, and makes no further call into an
//! application once the root abandons it.
//!
//! Each job runs under `catching`
//! (`books/dev/src/explanation/design/containment.md`, "A panic in a reader"):
//! a panic in one answers `Item::Panicked`, its one word for that job, and the
//! worker then takes nothing but its end, after which it drops its arena on its own thread and leaves the apartment, as at any
//! end.
//!
//! Its thread is in a single-threaded apartment, so while it is idle it
//! answers the messages of the window COM gives it ([`jobs`]).
//!
//! What it does with each message is [`Serving::take`], which the replay
//! runs too; here are its channel, its catch and its checkpoint item.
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
//! (`books/dev/src/explanation/design/dumps.md`, "Checkpoints"), its call caches
//! with it; the item is unstamped, so the part's line is its only trace. An item
//! queued behind its end is dropped with its channel, unwritten.

use std::num::NonZeroU64;

use verbatim_log::{self as log, Category};

use verbatim_reader_rules::crew::WorkerId;

pub use crate::{Lease, Leased};
use verbatim_reader_rules::job::{self, Catch, Serving, Taken, Unwound};
use verbatim_reader_rules::saved::{Saved, Unsaved};
use verbatim_reader_rules::shell::Item;
use verbatim_reader_rules::worker::Worker;
use verbatim_recording::line::{Apartment, Json, PartName};
use verbatim_recording::recorder::{Carrier, Parts as _, Recorder, Stamped, carrier};
use verbatim_win32::threads::{MayBlock, Sta};
use verbatim_windows_calls::api::carrier::AfterTurns;
use verbatim_windows_calls::api::{LiveTurns, OutsideCall, Over, Turn};

use verbatim_process::panics::catching;
use verbatim_reader_rules::platform::Runs;

use crate::System;
use crate::reader::platform::{Element, WinApis};
use crate::reader::shell::Served;
#[cfg(test)]
use crate::reader::shell::contained::StartFails;
use cancel::WorkerThread;
use jobs::{Inbox, Jobs};

pub mod cancel;
pub mod jobs;

/// A turn of a thread of a reader's, by which it hands on what it tells.
pub type InTurn<'t> = Turn<'t, LiveTurns<System>>;

/// What the root sends a worker.
pub type ToWorker<R> = job::ToWorker<Element, R>;

/// What a worker's channel carries: the root's messages, each stamped by
/// its `send` line, and the shell's unstamped checkpoint items.
#[derive(Debug)]
pub enum Posted<R: Served> {
    /// A message of the root's, boxed so that an item is a word.
    Stamped(Box<Stamped<ToWorker<R>>>),
    /// The shell's item, posted after the root's part: the worker writes
    /// its own, between jobs, of the root part of this line. It writes no
    /// `send` or `take` line, and the replay never makes one.
    Checkpoint(NonZeroU64),
}

/// Starts worker `id`'s thread, which runs each job it is sent, with its
/// `runs`, and gives what it tells the root to `done`, in the job's turn, until its end
/// or the drop of the channel's sending end, which is given back; one that cannot start tells `unstarted` why, its
/// first and only word, by what it writes by before its first turn, and
/// gives up its channel to it, unclosed, so that a message the root sends
/// it before it takes that word is no send to a closed channel. So a closed
/// channel is only a thread's that ended without a word, a defect (Claude,
/// 2026-12-22). It makes
/// its calls only while
/// `leased`'s lease is held.
///
/// # Errors
///
/// When its channel cannot be made, the thread started, or its id read.
pub fn spawn<R: Served>(
    id: WorkerId,
    runs: Runs,
    leased: Leased,
    (done, unstarted): (
        impl Fn(Item<Element, R>, &InTurn<'_>) + Send + 'static,
        impl FnOnce(WorkerId, String, Inbox<R>, &Carrier<carrier::Start>) + Send + 'static,
    ),
    recorder: &'static Recorder,
) -> std::io::Result<(Jobs<R>, WorkerThread)> {
    let (jobs, inbox) = jobs::channel()?;
    let name = verbatim_recording::threads::worker(id.get());
    let join = MayBlock::spawn(name, move |may_block| {
        run(
            id,
            (runs, leased),
            inbox,
            (&done, unstarted),
            may_block,
            recorder,
        );
    })?;
    Ok((jobs, WorkerThread::new(join)?))
}

/// The worker's thread. Its first line is written before it joins its apartment
/// and makes its client, which can take milliseconds with a job waiting, so that a
/// recording tells that time from the start of a thread. One that cannot join UI Automation tells the root
/// so as its first word, and the shell ends the reader with `StartFailed`.
fn run<R: Served>(
    id: WorkerId,
    (runs, leased): (Runs, Leased),
    jobs: Inbox<R>,
    (done, unstarted): (
        &impl Fn(Item<Element, R>, &InTurn<'_>),
        impl FnOnce(WorkerId, String, Inbox<R>, &Carrier<carrier::Start>),
    ),
    may_block: &MayBlock,
    recorder: &'static Recorder,
) {
    let name = verbatim_recording::threads::worker(id.get());
    let _ = recorder.thread(&name, "worker", Apartment::Sta);
    let start = Carrier::of(recorder);
    #[cfg(test)]
    match crate::reader::shell::contained::start_fails(id) {
        Some(StartFails::Saying) => {
            let error = "a worker's start fails at its fault point".to_owned();
            return never_began((id, error), jobs, unstarted, start);
        }
        Some(StartFails::Silently) => return,
        None => {}
    }
    let outside = Carrier::<carrier::Outside>::of(recorder);
    let joined = outside.attempt(OutsideCall::JoinSta, Sta::join);
    let platform = joined.and_then(|sta| {
        outside.attempt(OutsideCall::MakeClient, || {
            crate::reader::platform::worker(sta, runs, leased, recorder)
        })
    });
    let platform = match platform {
        Ok(platform) => platform,
        Err(error) => return never_began((id, error.to_string()), jobs, unstarted, start),
    };
    let turns = match LiveTurns::of_thread(System, start) {
        Ok(turns) => turns,
        Err(start) => {
            let error = "the worker's turns are open already".to_owned();
            return never_began((id, error), jobs, unstarted, start);
        }
    };
    let mut serving = Serving::new(id, Worker::new(id, platform, may_block.clone()));
    // The loop is over, and its line written, with every object still held.
    let _after = serve(id, &mut serving, &jobs, done, (recorder, turns));
    // Its objects are let go here, before it leaves the apartment.
    let charge = outside.act(OutsideCall::EndClient, || {
        crate::reader::platform::end(serving.end())
    });
    outside.act(OutsideCall::LeaveApartment, || charge.leave());
}

/// The end of a worker's thread that took no turn, for `error`: its one word,
/// by `unstarted`, and its loop over.
fn never_began<R: Served>(
    (id, error): (WorkerId, String),
    jobs: Inbox<R>,
    unstarted: impl FnOnce(WorkerId, String, Inbox<R>, &Carrier<carrier::Start>),
    start: Carrier<carrier::Start>,
) {
    unstarted(id, error, jobs, &start);
    let _after = start.over(&Over::Ended);
}

/// The live worker's catch of a job's panic, which it logs as a defect.
struct Contained(WorkerId);

impl Catch for Contained {
    fn catch<T>(self, run: impl FnOnce() -> T) -> Result<T, Unwound> {
        let Self(worker) = self;
        catching("a reader's worker job", || {
            #[cfg(test)]
            assert!(
                !verbatim_faults::hit(verbatim_faults::Fault::ReaderJobPanics, &worker.get()),
                "a reader's worker job panics at its fault point"
            );
            run()
        })
        .map_err(|panicked| {
            log::defect!(
                Category::Processes,
                worker = worker.get(),
                edge = panicked.edge,
                message = panicked.message(),
                "a worker's job panicked"
            );
            Unwound
        })
    }
}

/// Has the worker take each message `jobs` sends ([`Serving::take`]), giving
/// `done` what it tells the root, until its end or its channel's close, when
/// its turns are over.
fn serve<R: Served>(
    id: WorkerId,
    serving: &mut Serving<WinApis>,
    jobs: &Inbox<R>,
    done: &impl Fn(Item<Element, R>, &InTurn<'_>),
    (recorder, mut turns): (&'static Recorder, LiveTurns<System>),
) -> AfterTurns {
    while let Some(posted) = jobs.next() {
        let message = match posted {
            Posted::Stamped(message) => *message,
            Posted::Checkpoint(root) => {
                checkpoint(id, root, serving.checkpoint(), recorder);
                continue;
            }
        };
        let Ok((message, turn)) = Turn::start(&mut turns, message);
        let Ok(taken) = serving.take(message, Contained(id));
        match taken {
            Taken::Told(item) => done(item, &turn),
            Taken::LetGo => log::defect!(
                Category::Processes,
                worker = id.get(),
                "a job was sent to a worker whose job panicked; it is let go"
            ),
            Taken::Ended => break,
        }
    }
    turns.over(&Over::Ended)
}

/// Writes worker `id`'s part of the root part `root`, `saved`, none after a panic; a part that could not be saved is a defect,
/// logged, and its checkpoint is left not whole.
fn checkpoint(
    id: WorkerId,
    root: NonZeroU64,
    saved: Option<Result<Saved, Unsaved>>,
    recorder: &'static Recorder,
) {
    // The shell posts an item only to a worker at a post, idle at a quiet
    // turn, and the turn that takes a panic ends the worker, so it holds no
    // post: an item after a panic is a defect.
    let Some(saved) = saved else {
        log::defect!(
            Category::Processes,
            worker = id.get(),
            "a checkpoint item reached a worker whose job panicked; it writes no part"
        );
        return;
    };
    let state = saved
        .map_err(|unsaved| unsaved.to_string())
        .and_then(|saved| {
            Json::parse(saved.as_str().as_bytes()).map_err(|error| error.to_string())
        });
    match state {
        Ok(state) => {
            let name = PartName::Worker { worker: id.get() };
            // A lost line leaves the checkpoint not whole, which the
            // loader tells.
            let _written = Carrier::<carrier::Part>::of(recorder).part(name, root, state);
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

#[cfg(test)]
mod tests;
