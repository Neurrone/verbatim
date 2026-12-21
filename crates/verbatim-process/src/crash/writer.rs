//! The one thread that writes a process's dumps, one at a time and in the
//! order they were sent, since Microsoft documents the debug help library's
//! functions, [`MiniDumpWriteDump`](https://learn.microsoft.com/en-us/windows/win32/api/minidumpapiset/nf-minidumpapiset-minidumpwritedump)
//! among them, as single-threaded. It starts at the first dump, at a priority
//! below normal, and its owner ends it at the process's exit with
//! [`DumpWriter::finish`]. A dump that fails is logged and not tried again.

use std::convert::Infallible;
use std::io;
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::thread::JoinHandle;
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
        /// Closes as the thread ends.
        ended: Receiver<Infallible>,
        thread: JoinHandle<()>,
    },
}

/// A dump sent to the thread, and who is told what became of it.
struct Sent {
    dump: Dump,
    told: Box<dyn FnOnce(Written) + Send>,
}

/// How [`DumpWriter::finish`] left the thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[must_use = "its owner logs a dump left unfinished"]
pub enum WriterEnd {
    /// It has ended, with nothing left to write.
    Ended,
    /// It was still writing at the bound. It ends with the process, and what
    /// it was writing stays a part.
    StillWriting,
}

impl DumpWriter {
    /// Sends `dump` to the thread, starting it at the first, and has the
    /// thread give `told` what became of it. Where the dump cannot be sent,
    /// which is logged, or the process ends first, `told` is dropped, so a
    /// token it holds is answered by its drop.
    pub fn write(&mut self, dump: Dump, told: impl FnOnce(Written) + Send + 'static) {
        if matches!(self.0, State::Unstarted) {
            match spawn() {
                Ok(running) => self.0 = running,
                Err(error) => log::defect!(
                    Category::Processes,
                    %error, "the dump thread could not start; no dump"
                ),
            }
        }
        let State::Running { sender, .. } = &self.0 else {
            return;
        };
        let sent = Sent {
            dump,
            told: Box::new(told),
        };
        if sender.send(sent).is_err() {
            log::defect!(Category::Processes, "the dump thread has ended; no dump");
        }
    }

    /// Waits until `until` for every dump sent to be written and told, and
    /// for the thread's end. It is bounded because a write that never
    /// returned would hold the process's exit.
    pub fn finish(self, until: Instant) -> WriterEnd {
        let State::Running {
            sender,
            ended,
            thread,
        } = self.0
        else {
            return WriterEnd::Ended;
        };
        drop(sender);
        match ended.recv_timeout(until.saturating_duration_since(Instant::now())) {
            Ok(never) => match never {},
            Err(RecvTimeoutError::Timeout) => WriterEnd::StillWriting,
            Err(RecvTimeoutError::Disconnected) => {
                if thread.join().is_err() {
                    log::defect!(Category::Processes, "the dump thread panicked");
                }
                WriterEnd::Ended
            }
        }
    }
}

/// Starts the dump thread.
fn spawn() -> io::Result<State> {
    let (sender, receiver) = channel::<Sent>();
    let (ending, ended) = channel::<Infallible>();
    let thread = MayBlock::spawn("verbatim-dump", move |_| {
        // Dropped as the thread ends, however it does.
        let _ending = ending;
        prioritize_role("dump", ThreadPriority::BelowNormal);
        // The count of its dumps, which keeps their names apart.
        for (n, Sent { dump, told }) in (0_u64..).zip(receiver) {
            let written = write(dump, n);
            log_written(&written);
            told(written);
        }
    })?;
    Ok(State::Running {
        sender,
        ended,
        thread,
    })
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
