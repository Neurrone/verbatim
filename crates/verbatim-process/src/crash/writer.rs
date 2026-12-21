//! The one thread that writes a process's dumps, one at a time and in the
//! order they were sent, since Microsoft documents the debug help library's
//! functions, [`MiniDumpWriteDump`](https://learn.microsoft.com/en-us/windows/win32/api/minidumpapiset/nf-minidumpapiset-minidumpwritedump)
//! among them, as single-threaded. It starts at the first dump, at a priority
//! below normal, and its owner ends it at the process's exit with
//! [`DumpWriter::finish`]. A dump that fails is logged and not tried again.

use std::convert::Infallible;
use std::io;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SendError, Sender, channel};
use std::time::Instant;

use verbatim_log::{self as log, Category};
use verbatim_win32::threads::MayBlock;

use crate::recording::dump::{Dump, Written, write};
use crate::scheduling::{ThreadPriority, prioritize_role};

/// A process's dump thread, started at its first dump.
#[derive(Debug, Default)]
pub struct DumpWriter(State);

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
    },
}

/// A dump sent to the thread, and who is told what became of it.
struct Sent {
    dump: Dump,
    told: Box<dyn FnOnce(Written) + Send>,
    untold: Untold,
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
    /// Sends `dump` to the thread, starting it at the first, and has the
    /// thread give `told` what became of it. Where the dump cannot be sent,
    /// which is logged, or the process ends first, `told` is dropped, so a
    /// token it holds is answered by its drop, and a watch in the dump is
    /// left as it is, since the caller, who may be Core's thread, may neither
    /// wait for its snapshot nor free it.
    pub fn write(&mut self, dump: Dump, told: impl FnOnce(Written) + Send + 'static) {
        let (untold, last) = channel();
        let sent = Sent {
            dump,
            told: Box::new(told),
            untold: Untold(untold),
        };
        let sender = match std::mem::take(&mut self.0) {
            State::Running { sender, .. } => sender,
            State::Unstarted => match spawn() {
                Ok(sender) => sender,
                Err(error) => {
                    log::defect!(
                        Category::Processes,
                        %error, "the dump thread could not start; no dump"
                    );
                    sent.dump.abandon();
                    return;
                }
            },
        };
        if let Err(SendError(sent)) = sender.send(sent) {
            log::defect!(Category::Processes, "the dump thread has ended; no dump");
            sent.dump.abandon();
        }
        self.0 = State::Running { sender, last };
    }

    /// Waits until `until` for every dump sent to be written and told. A
    /// bound already past asks only whether each has been. It is bounded
    /// because a write that never returned would hold the process's exit.
    pub fn finish(self, until: Instant) -> WriterEnd {
        let State::Running { last, .. } = &self.0 else {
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
/// come, giving what sends to it.
fn spawn() -> io::Result<Sender<Sent>> {
    let (sender, receiver) = channel::<Sent>();
    let _thread = MayBlock::spawn("verbatim-dump", move |_| {
        prioritize_role("dump", ThreadPriority::BelowNormal);
        // The count of its dumps, which keeps their names apart.
        for (n, sent) in (0_u64..).zip(receiver) {
            let Sent { dump, told, untold } = sent;
            let written = write(dump, n);
            log_written(&written);
            told(written);
            drop(untold);
        }
    })?;
    Ok(sender)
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
