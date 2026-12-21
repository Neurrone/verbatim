//! Core's watch over one child: a wait on the child's `asked` on Windows'
//! thread pool, armed once, whose callback is the only place a child is
//! snapshotted, and the ender, a short-lived thread that ends a hung child,
//! or one that asked and stays (`docs/design/crash-dumps.md`, "The model").
//!
//! The watch, its callback and an ender share the child's link, process and
//! job, whose last drop only closes handles, so any thread may do it. The
//! snapshot goes from the callback through the watch's channel to the dump
//! thread, which frees it. Dropping a watch, or what is [`Coming`] from one,
//! on any thread waits for no callback and frees no snapshot, by their types:
//! the pool's wait ends without its callback, and a snapshot on its way is
//! not freed by its drop.

use std::io;
use std::mem::ManuallyDrop;
use std::os::windows::io::OwnedHandle;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SendError, channel};
use std::sync::{Arc, OnceLock};

use verbatim_log::{self as log, Category};
use verbatim_model::Pid;
use verbatim_protocol::peer::end::{CRASH_EXIT_BOUND, ENDED_BY_CORE, SNAPSHOT_LIMIT};
use verbatim_win32::process::{ExitWait, Exiting, Met};
use verbatim_win32::threads::MayBlock;

use super::link::{Answered, CrashLink};
use super::record::{CrashRecord, UnwrittenRecord};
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
    /// That Core ends it as hung, and so has an ender for it: said by Core's
    /// thread, before its ask, for the callback.
    hung: OnceLock<()>,
}

/// The watch over one child, armed until its end ([`Self::close`]) or drop.
#[derive(Debug)]
pub struct CrashWatch {
    wait: ExitWait,
    answers: Receiver<OnItsWay>,
    child: Arc<Child>,
}

/// What a child's callback answered, on its way to the dump thread. Its drop
/// frees no snapshot, since it may be any thread's: one that is never taken is
/// left, with its clone of the child's memory, until this process ends.
struct OnItsWay {
    record: Result<CrashRecord, UnwrittenRecord>,
    snapshot: Result<ManuallyDrop<Snapshot>, u32>,
}

impl OnItsWay {
    fn of(Answered { record, snapshot }: Answered) -> Self {
        Self {
            record,
            snapshot: snapshot.map(ManuallyDrop::new),
        }
    }

    /// The answer, taken: its drop frees the snapshot.
    fn taken(self) -> Answered {
        Answered {
            record: self.record,
            snapshot: self.snapshot.map(ManuallyDrop::into_inner),
        }
    }
}

/// The snapshot of a child that was asked for, taken or still being taken,
/// for the dump thread, which alone waits for it and frees it.
#[derive(Debug)]
pub struct Coming {
    answers: Receiver<OnItsWay>,
    child: Arc<Child>,
}

/// Who asked for a child's snapshot, by its record.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Asked {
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
        capture: impl FnOnce(&ProcessHandle, u32) -> Result<Snapshot, u32> + Send + 'static,
    ) -> io::Result<Self> {
        let asked = Exiting::event(link.asked().handle().try_clone()?);
        let child = Arc::new(Child {
            link,
            process,
            job,
            pid,
            hung: OnceLock::new(),
        });
        let (answers, coming) = channel();
        let watched = Arc::clone(&child);
        let wait = ExitWait::start(asked, move || {
            let ((), told) = watched.link.answer(
                || capture(&watched.process, watched.pid.get()),
                |answered| {
                    // The clone is a process of its own, in any job a launcher
                    // put Core in, which only its pid tells from a child.
                    let snapshot = answered.snapshot.as_ref().ok();
                    let clone = snapshot.and_then(|snapshot| snapshot.clone_pid().ok());
                    // The child's end logs the defect.
                    log::info!(
                        Category::Processes,
                        pid = watched.pid.get(),
                        record = ?answered.record,
                        taken = answered.snapshot.is_ok(), ?clone,
                        "a child is snapshotted"
                    );
                    if let Err(SendError(unwanted)) = answers.send(OnItsWay::of(answered)) {
                        // With no one to write it, it is freed here.
                        drop(unwanted.taken());
                    }
                },
            );
            if let Err(error) = told {
                log::warning!(
                    Category::Processes,
                    pid = watched.pid.get(), %error,
                    "a snapshotted child could not be told to end"
                );
            }
            if watched.hung.get().is_none()
                && let Err(error) = ender(&watched, Child::end_lingering)
            {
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
            answers: coming,
            child,
        })
    }

    /// Ends the watch: what is coming of its snapshot, or none where neither
    /// the child nor Core had asked for one, and none will be taken. Windows'
    /// wait holds that it was asked, which the child cannot take back.
    #[must_use]
    pub fn close(self) -> Option<Coming> {
        let Self {
            wait,
            answers,
            child,
        } = self;
        match wait.end() {
            Met::No => None,
            Met::Yes => Some(Coming { answers, child }),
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
        // Set already where Core ended it before; its first ender ends it.
        let _again = self.child.hung.set(());
        self.child.link.asked().set()?;
        ender(&self.child, Child::end_answered)
    }
}

impl Coming {
    /// Who asked for it, as the child's page says now.
    #[must_use]
    pub fn asked(&self) -> Asked {
        if self.child.link.page().read().is_ok() {
            Asked::Crashed
        } else {
            Asked::Unrecorded
        }
    }

    /// The snapshot and the record, waited for at most [`SNAPSHOT_LIMIT`].
    /// Called on the dump thread.
    ///
    /// # Errors
    ///
    /// The capture failed, or did not end in time: its callback then frees the
    /// snapshot itself if it still comes.
    pub(super) fn resolve(self) -> io::Result<(Snapshot, Option<CrashRecord>)> {
        match self.answers.recv_timeout(SNAPSHOT_LIMIT) {
            Ok(answered) => {
                let Answered { record, snapshot } = answered.taken();
                snapshot
                    .map(|snapshot| (snapshot, record.ok()))
                    .map_err(|code| {
                        io::Error::other(format!("the snapshot failed with error {code}"))
                    })
            }
            Err(RecvTimeoutError::Timeout) => Err(io::Error::other(format!(
                "the snapshot did not come within {SNAPSHOT_LIMIT:?}"
            ))),
            Err(RecvTimeoutError::Disconnected) => {
                Err(io::Error::other("the snapshot's callback ended"))
            }
        }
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
