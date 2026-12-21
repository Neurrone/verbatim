//! Core's watch over one child: a wait on the child's `asked` on Windows'
//! thread pool, armed once, whose callback is the only place a child is
//! snapshotted, and the ender, a short-lived thread that ends a hung child,
//! or one that asked and stays (`docs/design/crash-dumps.md`, "The model").
//!
//! The watch, its callback and an ender share the child's link, process and
//! job, whose last drop only closes handles, so any thread may do it. The
//! snapshot goes from the callback through the watch's channel to the dump
//! thread, which frees it.

use std::io;
use std::mem::ManuallyDrop;
use std::os::windows::io::OwnedHandle;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};

use verbatim_log::{self as log, Category};
use verbatim_model::Pid;
use verbatim_protocol::peer::end::{CRASH_EXIT_BOUND, ENDED_BY_CORE, SNAPSHOT_LIMIT};
use verbatim_win32::process::{ExitWait, Exiting};
use verbatim_win32::threads::MayBlock;

use super::link::{Answered, CrashLink};
use super::record::CrashRecord;
use super::snapshot::Snapshot;
use crate::guardian::job::ProcessHandle;
use crate::launch::end_job;

/// What a watch, its callback and an ender share of a child.
#[derive(Debug)]
struct Child {
    link: CrashLink,
    process: ProcessHandle,
    job: OwnedHandle,
    pid: Pid,
}

/// The watch over one child, armed until its drop. A drop on Core's thread is
/// for a child that has exited and not asked ([`Self::asked`]), since it waits
/// for a callback that runs; any other goes to the dump thread.
#[derive(Debug)]
pub struct CrashWatch {
    wait: ExitWait,
    coming: Receiver<Answered>,
    child: Arc<Child>,
}

/// Whether a child, or Core for it, asked for its snapshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
    /// No one did: there is none.
    No,
    /// The child did, and its record is whole.
    Crashed,
    /// Core did, for a hung child, or a child that wrote no whole record.
    Unrecorded,
}

impl CrashWatch {
    /// Watches over `child`, its process with every right its creation gave,
    /// its job and its id, which holds the other side of `link`. At its ask,
    /// made already or to come, the callback has `capture` snapshot it, sends
    /// what came of it, tells the child to end, and starts its ender.
    ///
    /// # Errors
    ///
    /// The handle or the pool's wait that could not be made.
    pub fn start(
        link: CrashLink,
        (process, job, pid): (ProcessHandle, OwnedHandle, Pid),
        capture: impl Fn(&ProcessHandle, u32) -> Result<Snapshot, u32> + Send + Sync + 'static,
    ) -> io::Result<Self> {
        let asked = Exiting::event(link.asked().handle().try_clone()?);
        let child = Arc::new(Child {
            link,
            process,
            job,
            pid,
        });
        let (answers, coming) = channel();
        let watched = Arc::clone(&child);
        let wait = ExitWait::start(asked, move || {
            let ((), told) = watched.link.answer(
                || capture(&watched.process, watched.pid.get()),
                |answered| {
                    // The child's end logs the defect.
                    log::info!(
                        Category::Processes,
                        pid = watched.pid.get(),
                        record = ?answered.record,
                        taken = answered.snapshot.is_ok(),
                        "a child is snapshotted"
                    );
                    // With no one to write it, it is freed here.
                    drop(answers.send(answered));
                },
            );
            if let Err(error) = told {
                log::warning!(
                    Category::Processes,
                    pid = watched.pid.get(), %error,
                    "a snapshotted child could not be told to end"
                );
            }
            if let Err(error) = ender(&watched, Child::end_lingering) {
                log::warning!(
                    Category::Processes,
                    pid = watched.pid.get(), %error,
                    "a child's ender could not start; its end is waited for here"
                );
                watched.end_lingering();
            }
        })?;
        Ok(Self {
            wait,
            coming,
            child,
        })
    }

    /// Whether the child's snapshot was asked for, and by whom.
    #[must_use]
    pub fn asked(&self) -> Asked {
        if !self.child.link.asked().is_set() {
            Asked::No
        } else if self.child.link.page().read().is_ok() {
            Asked::Crashed
        } else {
            Asked::Unrecorded
        }
    }

    /// Ends the child, which is hung, once it is snapshotted or
    /// [`SNAPSHOT_LIMIT`] has passed, on a thread of its own. The ask is made
    /// here, before that thread starts, so that the child's exit, taken by the
    /// caller, always finds it made (Claude, 2026-12-21).
    ///
    /// # Errors
    ///
    /// The ask could not be made or the thread could not start; the child is
    /// then its caller's to end.
    pub(crate) fn end_hung(&self) -> io::Result<()> {
        self.child.link.asked().set()?;
        ender(&self.child, Child::end_answered)
    }

    /// The snapshot and the record, waited for at most [`SNAPSHOT_LIMIT`].
    /// Called on the dump thread.
    ///
    /// # Errors
    ///
    /// The capture failed, or did not end in time: the pool's wait is then
    /// leaked, since its drop would wait for the stuck callback, which frees
    /// the snapshot itself if it still comes.
    pub(super) fn resolve(self) -> io::Result<(Snapshot, Option<CrashRecord>)> {
        let Self { wait, coming, .. } = self;
        let miss = match coming.recv_timeout(SNAPSHOT_LIMIT) {
            Ok(Answered { record, snapshot }) => {
                return snapshot
                    .map(|snapshot| (snapshot, record.ok()))
                    .map_err(|code| {
                        io::Error::other(format!("the snapshot failed with error {code}"))
                    });
            }
            Err(RecvTimeoutError::Timeout) => {
                format!("the snapshot did not come within {SNAPSHOT_LIMIT:?}")
            }
            Err(RecvTimeoutError::Disconnected) => "the snapshot's callback ended".to_owned(),
        };
        let _leaked = ManuallyDrop::new(wait);
        Err(io::Error::other(miss))
    }

    /// Lets go of the watch of a child that asked, on a thread that may not
    /// block: it is leaked, with the snapshot it may hold, until the process
    /// ends, since its drop could wait for the callback and free the snapshot.
    pub fn abandon(self) {
        let _leaked = ManuallyDrop::new(self);
    }
}

/// Starts `child`'s ender, which runs `end` and is joined by no one.
fn ender(child: &Arc<Child>, end: fn(&Child)) -> io::Result<()> {
    let child = Arc::clone(child);
    MayBlock::spawn("verbatim-ender", move |_| end(&child)).map(drop)
}

impl Child {
    /// Ends a hung child once it is answered, or at [`SNAPSHOT_LIMIT`].
    fn end_answered(&self) {
        match self.link.taken().wait(SNAPSHOT_LIMIT) {
            Ok(true) => {}
            Ok(false) => log::warning!(
                Category::Processes,
                pid = self.pid.get(), limit = ?SNAPSHOT_LIMIT,
                "a hung child is ended before its snapshot came"
            ),
            Err(error) => log::warning!(
                Category::Processes,
                pid = self.pid.get(), %error, "a hung child's snapshot cannot be waited for"
            ),
        }
        self.end();
    }

    /// Ends a snapshotted child unless it ends within [`CRASH_EXIT_BOUND`].
    fn end_lingering(&self) {
        match self.process.wait_exit(CRASH_EXIT_BOUND) {
            Ok(true) => return,
            Ok(false) => log::warning!(
                Category::Processes,
                pid = self.pid.get(), limit = ?CRASH_EXIT_BOUND,
                "a child that asked for its snapshot did not end; it is ended"
            ),
            Err(error) => log::warning!(
                Category::Processes,
                pid = self.pid.get(), %error, "a snapshotted child's exit cannot be waited for"
            ),
        }
        self.end();
    }

    /// Ends every process of its job, as ended by Core.
    fn end(&self) {
        if let Err(error) = end_job(&self.job, ENDED_BY_CORE) {
            log::defect!(
                Category::Processes,
                pid = self.pid.get(), %error, "a child could not be ended"
            );
        }
    }
}

#[cfg(test)]
#[path = "watch_tests.rs"]
pub(super) mod tests;
