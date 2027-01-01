//! Core's watch over one child: a wait on the child's `asked` on Windows'
//! thread pool, armed once, whose callback is the only place a child is
//! snapshotted, and the ender, a short-lived thread that ends a hung child,
//! or one that asked and stays (`books/dev/src/explanation/design/dumps.md`,
//! "The crash link").
//!
//! The watch, its callback and an ender share the child's link, process and
//! job, whose last drop only closes handles, so any thread may do it. The
//! snapshot goes from the callback to the dump thread, which frees it
//! ([`handing_on`]). Dropping a watch on any thread waits for no callback and
//! frees no snapshot: the pool's wait ends without its callback, and
//! [`Coming`]'s drop frees nothing.

use std::io;
use std::sync::Arc;

use verbatim_log::{self as log, Category};
use verbatim_model::Pid;
use verbatim_protocol::peer::end::{CRASH_EXIT_BOUND, ENDED_BY_CORE, SNAPSHOT_LIMIT};
use verbatim_win32::process::{ExitWait, Exiting, Met};
use verbatim_win32::threads::MayBlock;

use crate::job::ProcessHandle;
use crate::launch::ReaderJob;
use verbatim_process_record::crash::{Coming, CrashLink, Snapshot, handing_on};

/// What a watch, its callback and an ender share of a child.
#[derive(Debug)]
struct Child {
    link: Arc<CrashLink>,
    process: ProcessHandle,
    job: ReaderJob,
    pid: Pid,
}

/// The watch over one child, armed until its end ([`Self::close`]) or drop.
#[derive(Debug)]
pub struct CrashWatch {
    wait: ExitWait,
    coming: Coming,
    child: Arc<Child>,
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
        (process, job, pid): (ProcessHandle, ReaderJob, Pid),
        capture: impl FnOnce(&ProcessHandle, u32) -> Result<Snapshot, u32> + Send + 'static,
    ) -> io::Result<Self> {
        let asked = Exiting::event(link.asked().handle().try_clone()?);
        let link = Arc::new(link);
        let (hand_on, coming) = handing_on(Arc::clone(&link));
        let child = Arc::new(Child {
            link,
            process,
            job,
            pid,
        });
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
                    hand_on.send(answered);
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

    /// Ends the watch: what is coming of its snapshot, or none where neither
    /// the child nor Core had asked for one, and none will be taken. Windows'
    /// wait holds that it was asked, which the child cannot take back.
    #[must_use]
    pub fn close(self) -> Option<Coming> {
        match self.wait.end() {
            Met::No => None,
            Met::Yes => Some(self.coming),
        }
    }

    /// Ends the child, which is hung, once it is snapshotted or
    /// [`SNAPSHOT_LIMIT`] has passed, on a thread of its own. The ask is made
    /// here, before that thread starts, so that the child's exit, taken by the
    /// caller, always finds it made (Claude, 2026-12-21). The callback, which
    /// the ask reaches, starts an ender too, which only sees the exit.
    ///
    /// # Errors
    ///
    /// The ask could not be made or the thread could not start; the child is
    /// then its caller's to end.
    pub(crate) fn end_hung(&self) -> io::Result<()> {
        self.child.link.asked().set()?;
        ender(&self.child, Child::end_answered)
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
        match self.link.answered_within(SNAPSHOT_LIMIT) {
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
        if let Err(error) = self.job.end(ENDED_BY_CORE) {
            log::defect!(
                Category::Processes,
                pid = self.pid.get(), %error, "a child could not be ended"
            );
        }
    }
}

#[cfg(test)]
#[path = "watch_host_tests.rs"]
mod host_tests;
#[cfg(test)]
#[path = "watch_tests.rs"]
mod tests;
