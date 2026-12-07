//! The waiter threads: each waits on its wake and up to
//! [`MOST_WAITED`] processes, and tells the root of each exit
//! (`books/dev/src/reference/crates/verbatim-reader-windows.md`,
//! "Callbacks and hooks"). Which
//! processes are known is the root's fact (the listener's `apps`); a
//! waiter holds only the handles the root thread hands it, and the shell
//! counts how many each holds, to hand the next to one with room.

use std::sync::Arc;
use std::sync::mpsc::{self, Sender, TryRecvError};
use std::thread::JoinHandle;

use verbatim_model::DEFECT_TARGET;
use verbatim_model::peer::ProcessKey;
use verbatim_win32::process::{Exiting, MOST_WAITED, Opened, Waited, Wake, open_to_wait, wait_any};

/// Told of a process's exit: by the waiter that saw it, by its place among
/// the waiters, or `None` for one that had exited when it was asked for.
pub type Exited = Arc<dyn Fn(Option<usize>, ProcessKey) + Send + Sync>;

/// One waiter thread, as the root thread reaches it.
struct Waiter {
    handed: Sender<(ProcessKey, Exiting)>,
    wake: Arc<Wake>,
    /// How many processes it waits on.
    held: usize,
    join: JoinHandle<()>,
}

/// The waiter threads of a reader, on its root thread.
pub struct Waiters {
    waiters: Vec<Waiter>,
    exited: Exited,
}

impl std::fmt::Debug for Waiters {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Waiters")
            .field("waiters", &self.waiters.len())
            .finish_non_exhaustive()
    }
}

impl Waiters {
    /// No waiter yet; each exit is told to `exited`.
    #[must_use]
    pub fn new(exited: Exited) -> Self {
        Self {
            waiters: Vec::new(),
            exited,
        }
    }

    /// Reports when `key`'s process exits: at once for one that has, or
    /// whose id names a later process now; never for one Windows lets no
    /// one open, as `ProcessKey` documents. Otherwise its handle goes to
    /// the first waiter with room, a new one when none has.
    ///
    /// # Errors
    ///
    /// The error when a new waiter's wake or thread cannot be made.
    pub fn await_exit(&mut self, key: ProcessKey) -> std::io::Result<()> {
        let Some(created) = key.created else {
            return Ok(());
        };
        let exiting = match open_to_wait(key.pid.0, created) {
            Opened::Running(exiting) => exiting,
            Opened::Exited => {
                (self.exited)(None, key);
                return Ok(());
            }
            Opened::Refused => {
                tracing::debug!(
                    pid = key.pid.0,
                    "a process to wait for cannot be opened now"
                );
                return Ok(());
            }
            // It may run, so its exit is not told; it is not waited on.
            Opened::Failed(error) => {
                tracing::warn!(pid = key.pid.0, %error,
                    "a process to wait for could not be opened");
                return Ok(());
            }
        };
        let with_room = self
            .waiters
            .iter_mut()
            .enumerate()
            .find(|(_, waiter)| waiter.held < MOST_WAITED);
        let (at, waiter) = if let Some(found) = with_room {
            found
        } else {
            let at = self.waiters.len();
            let started = start(at, Arc::clone(&self.exited))?;
            (at, self.waiters.push_mut(started))
        };
        if waiter.handed.send((key, exiting)).is_err() {
            tracing::error!(target: DEFECT_TARGET, waiter = at, "a waiter thread has ended");
            return Ok(());
        }
        waiter.held = waiter.held.saturating_add(1);
        waiter.wake.set();
        Ok(())
    }

    /// Takes note that waiter `at` told an exit, so holds one process less.
    pub fn exited(&mut self, at: usize) {
        if let Some(waiter) = self.waiters.get_mut(at) {
            waiter.held = waiter.held.saturating_sub(1);
        }
    }

    /// Ends every waiter, and returns once each thread has.
    pub fn end(self) {
        for waiter in self.waiters {
            drop(waiter.handed);
            waiter.wake.set();
            let _ = waiter.join.join();
        }
    }
}

/// Starts waiter `at`.
fn start(at: usize, exited: Exited) -> std::io::Result<Waiter> {
    let wake = Arc::new(Wake::new()?);
    let (handed, taken) = mpsc::channel::<(ProcessKey, Exiting)>();
    let woken = Arc::clone(&wake);
    let join = std::thread::Builder::new()
        .name(format!("verbatim-waiter-{at}"))
        .spawn(move || {
            let mut keys = Vec::new();
            let mut processes = Vec::new();
            loop {
                match wait_any(&woken, &processes) {
                    // Everything handed over is taken before the next wait,
                    // so no handle handed with a wake is missed.
                    Ok(Waited::Woken) => loop {
                        match taken.try_recv() {
                            Ok((key, process)) => {
                                keys.push(key);
                                processes.push(process);
                            }
                            Err(TryRecvError::Empty) => break,
                            Err(TryRecvError::Disconnected) => return,
                        }
                    },
                    Ok(Waited::Exited(index)) => {
                        let key = keys.swap_remove(index);
                        drop(processes.swap_remove(index));
                        exited(Some(at), key);
                    }
                    Err(error) => {
                        tracing::error!(target: DEFECT_TARGET, waiter = at, %error,
                            "a waiter's wait failed; it tells no more exits");
                        return;
                    }
                }
            }
        })?;
    Ok(Waiter {
        handed,
        wake,
        held: 0,
        join,
    })
}
