//! The one thread that writes a process's dumps, and the rests of the rings
//! its recording lacks, one at a time and in the
//! order they were sent, since Microsoft documents the debug help library's
//! functions, [`MiniDumpWriteDump`](https://learn.microsoft.com/en-us/windows/win32/api/minidumpapiset/nf-minidumpapiset-minidumpwritedump)
//! among them, as single-threaded. It starts at the first dump, at normal
//! priority, and its owner ends it at the process's exit with
//! [`DumpWriter::finish`], which lends it the waiting thread's priority. A
//! dump that fails is logged and not tried again.

use std::convert::Infallible;
use std::io;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SendError, Sender, channel};
use std::thread::JoinHandle;
use std::time::Instant;

use verbatim_log::{self as log, Category};
use verbatim_recording::ids::LogId;
use verbatim_recording::recorder::Recorder;
use verbatim_win32::scheduling::lend_priority;
use verbatim_win32::threads::MayBlock;

use crate::recording::dump::{Dump, Written, write};

/// A process's dump thread, started at its first dump.
#[derive(Debug)]
pub struct DumpWriter {
    state: State,
    /// What writes each step of a dump.
    recorder: &'static Recorder,
}

/// The dump thread's state.
#[derive(Debug, Default)]
enum State {
    /// No dump has been sent, or its thread could not start.
    #[default]
    Unstarted,
    /// It runs, writing each dump sent to it.
    Running {
        sender: Sender<Sent>,
        /// Closes once the last dump sent is told, and so every one, since
        /// the thread tells them in the order they were sent.
        last: Receiver<Infallible>,
        /// The thread, to lend it a priority.
        thread: JoinHandle<()>,
    },
}

/// The thread's role, as a refused priority's line names it.
const ROLE: &str = "dump";

/// A dump or a rest sent to the thread.
struct Sent {
    job: Job,
    untold: Untold,
}

/// What the thread writes.
enum Job {
    /// A dump, and who is told what became of it.
    Dump(Dump, Box<dyn FnOnce(Written) + Send>),
    /// The rest of a log, by what saves it.
    Rest(LogId, Box<dyn FnOnce() -> io::Result<()> + Send>),
}

/// A dump's own token that it is not yet told, dropped once it is: its drop
/// closes the channel [`State::Running`] holds of the last dump sent.
struct Untold(#[expect(dead_code, reason = "held for its drop")] Sender<Infallible>);

impl Drop for Untold {
    /// The thread's panic drops the token of the dump it was at and of each
    /// after it, none of which is told.
    fn drop(&mut self) {
        if std::thread::panicking() {
            log::defect!(
                Category::Processes,
                "the dump thread panicked before a dump was told"
            );
        }
    }
}

/// What [`DumpWriter::finish`] found of the dumps sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use = "its owner logs a dump left unfinished"]
pub enum WriterEnd {
    /// None is left to write or to tell.
    Done,
    /// One was not yet told at the bound. The thread ends with the process,
    /// and what it was writing stays a part.
    StillWriting,
}

impl DumpWriter {
    /// One that no dump has been sent to, the steps of each written by `recorder`.
    #[must_use]
    pub const fn new(recorder: &'static Recorder) -> Self {
        Self {
            state: State::Unstarted,
            recorder,
        }
    }

    /// Sends `dump` to the thread, starting it at the first, and has the
    /// thread give `told` what became of it. Where the dump cannot be sent,
    /// which is logged, or the process ends first, `told` is dropped, so a
    /// token it holds is answered by its drop, and so is the dump, whose
    /// drop waits for no snapshot still coming and frees none.
    pub fn write(&mut self, dump: Dump, told: impl FnOnce(Written) + Send + 'static) {
        self.send(Job::Dump(dump, Box::new(told)));
    }

    /// Sends the rest of `log` to the thread, which saves it with `save`
    /// after what was sent before, and logs one that fails.
    pub fn save_rest(
        &mut self,
        log: LogId,
        save: impl FnOnce() -> io::Result<()> + Send + 'static,
    ) {
        self.send(Job::Rest(log, Box::new(save)));
    }

    /// Sends `job` to the thread, starting it at the first.
    fn send(&mut self, job: Job) {
        let (untold, last) = channel();
        let sent = Sent {
            job,
            untold: Untold(untold),
        };
        let (sender, thread) = match std::mem::take(&mut self.state) {
            State::Running { sender, thread, .. } => (sender, thread),
            State::Unstarted => match spawn(self.recorder) {
                Ok(started) => started,
                Err(error) => {
                    log::defect!(
                        Category::Processes,
                        %error, "the dump thread could not start; no dump"
                    );
                    return;
                }
            },
        };
        if let Err(SendError(_sent)) = sender.send(sent) {
            log::defect!(Category::Processes, "the dump thread has ended; no dump");
        }
        self.state = State::Running {
            sender,
            last,
            thread,
        };
    }

    /// Runs the thread at the caller's priority from here on, since the
    /// process's exit has begun and waits for it within a bound: at normal
    /// priority it shares the processors with every other program's work.
    pub fn hurry(&self) {
        if let State::Running { thread, .. } = &self.state {
            lend_priority(ROLE, thread);
        }
    }

    /// [`Self::written`], as the last thing asked: nothing is sent after it.
    pub fn finish(self, until: Instant) -> WriterEnd {
        self.written(until)
    }

    /// Waits until `until` for everything sent to be written and told. A
    /// bound already past asks only whether each has been. It is bounded
    /// because a write that never returned would hold the process's exit.
    /// The thread is hurried first ([`Self::hurry`]).
    pub fn written(&self, until: Instant) -> WriterEnd {
        self.hurry();
        let State::Running { last, .. } = &self.state else {
            return WriterEnd::Done;
        };
        match last.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Ok(never) => match never {},
            Err(RecvTimeoutError::Timeout) => WriterEnd::StillWriting,
            Err(RecvTimeoutError::Disconnected) => WriterEnd::Done,
        }
    }
}

/// Starts the dump thread, which ends once what is sent to it can no longer
/// come, giving what sends to it and the thread.
fn spawn(recorder: &'static Recorder) -> io::Result<(Sender<Sent>, JoinHandle<()>)> {
    let (sender, receiver) = channel::<Sent>();
    let thread = MayBlock::spawn("verbatim-dump", move |_| {
        // A count that keeps its dumps' names apart.
        for (n, sent) in (0_u64..).zip(receiver) {
            let Sent { job, untold } = sent;
            match job {
                Job::Dump(dump, told) => {
                    let written = write(dump, n, recorder);
                    log_written(&written);
                    told(written);
                }
                Job::Rest(log, save) => match save() {
                    Ok(()) => log::info!(
                        Category::Recording,
                        %log, "the rest of a process's log was saved"
                    ),
                    Err(error) => log::warning!(
                        Category::Recording,
                        %log, %error,
                        "the rest of a process's log was not saved; it was not recorded, or its log ends early"
                    ),
                },
            }
            drop(untold);
        }
    })?;
    Ok((sender, thread))
}

/// Logs what became of a dump.
fn log_written(written: &Written) {
    match &written.minidump {
        Some(Ok(path)) => log::info!(
            Category::Processes,
            path = %path.display(), "a minidump was written"
        ),
        Some(Err(error)) => log::defect!(
            Category::Processes,
            %error, "a minidump could not be written"
        ),
        None => {}
    }
    match &written.trace {
        Some(Ok(path)) => log::info!(
            Category::Recording,
            path = %path.display(), "a dump was written"
        ),
        Some(Err(error)) => log::warning!(
            Category::Recording,
            %error, "a dump could not be written"
        ),
        None => {}
    }
}

#[cfg(test)]
#[path = "writer_tests.rs"]
mod tests;
