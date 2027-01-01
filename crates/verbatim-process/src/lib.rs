//! The life of a program Verbatim starts: its start in a job, what it and its starter
//! reach each other by, the watch over it, and its end.
//!
//! - `launch`: Core's start of a reader and of a synthesizer host ([`launch_reader`],
//!   [`launch_host`]), each [`Contained`] or [`Kept`] by its job.
//! - [`job`]: the guardian's start of a Core in its generation's job and of the
//!   recording process outside it, and the handles of processes that they, the
//!   guardian and a launch hold.
//! - [`links`]: the lines programs are started with, the handles they inherit, and
//!   what those handles are: the Core page, the requests' pipe and the recording
//!   process's.
//! - [`watch`]: Core's wait for a reader's ask to be snapshotted, and the end of one
//!   that hangs or lingers.
//! - [`start_fault`](links::start_fault): a test's fault at a program's start, which
//!   each takes only under its own prefix.
//! - [`instance`]: whether a Verbatim runs in this session.
//!
//! What is kept of a program to be read after its run, its log, recording and dumps, is
//! `verbatim-process-record`'s, which this crate gives each child.
//!
//! A child of Core's is created inside a job object
//! (`PROC_THREAD_ATTRIBUTE_JOB_LIST`), so it is contained from its first
//! instruction. A synthesizer host's dies with Core's job handle, whatever
//! ends Core; a reader's ([`launch_reader`]) does not kill on close, so that
//! the reader shuts down cleanly after Core's death, and the guardian's job
//! ends what is left. In a build instrumented for coverage every child ends
//! instead when its pipes close, so it writes its profile.
//! Creation and containment are one step: a Core that dies while
//! launching a child cannot leave it outside a job, running or suspended.
//! It talks to Core over two pipes the caller makes, typically with
//! [`verbatim_pipes::overlapped::pipe`], whose child ends it inherits; it inherits exactly
//! those, what its links name and its log file, never another child's handles, so two launches
//! running at once cannot keep each other's pipes open. Those handles are
//! made non-inheritable and are inheritable only for the duration of the
//! `CreateProcessW` call that launches the child, so another process
//! creation elsewhere in Core that inherits every inheritable handle can
//! pick them up only if it runs at that same moment; Core creates
//! processes only through this crate today, every one with a handle list.
//! The child makes its copies non-inheritable as it takes them
//! ([`inherited_pipe_handles`](links::inherited::inherited_pipe_handles)), so no process it creates can hold its
//! pipes open after it exits either. Each child's
//! standard output and error go to a log file named for it in this
//! launch's log directory.
//!
//! Tier: Windows-specific. Its one thread is a watch's ender, which ends a child that hangs or lingers; a watch's callback runs on Windows' thread pool. Start reading at `launch`.

// Unit tests may panic, index, cast and compute freely.
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::exit,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::panic_in_result_fn,
        clippy::string_slice,
        clippy::unreachable,
        clippy::unwrap_in_result,
        clippy::unwrap_used,
        clippy::wildcard_enum_match_arm
    )
)]
// A wrapper crate: it wraps a Windows or C interface behind a safe API, so
// its unsafe code is allowed here and denied in every crate that uses it.
#![allow(unsafe_code)]

pub mod guardian;
pub mod instance;
pub mod job;
mod launch;
pub mod links;
#[cfg(any(test, feature = "test-support"))]
pub mod testing;
pub mod watch;

use std::ffi::OsString;
use std::io;
use std::os::windows::io::{AsRawHandle, OwnedHandle};
use std::path::Path;

use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
#[cfg(coverage)]
use windows::Win32::System::JobObjects::TerminateJobObject;
use windows::Win32::System::Threading::WaitForSingleObject;

use verbatim_process_record::log::ProcessName;
use verbatim_recording::recorder::Recorder;
use verbatim_win32::process::QueryHandle;
use verbatim_win32::system::System;
use verbatim_win32::threads::MayBlock;
use verbatim_win32::values::wait_milliseconds;
use verbatim_windows_calls::ended::{self, Exit};

pub use launch::{
    ChildEnds, EndRefused, Kept, KillOnClose, ReaderGiven, ReaderJob, command_line, launch_host,
    launch_reader,
};
#[cfg(any(test, feature = "test-support"))]
pub use launch::{launch_kept, launch_with_ends};

/// What to launch.
pub struct ChildSpec<'a> {
    /// The executable.
    pub exe: &'a Path,
    /// The command-line arguments, given the raw values of the child's two
    /// inherited pipe handles: the one it reads commands from, then the one
    /// it writes messages to.
    pub arguments: &'a dyn Fn(usize, usize) -> OsString,
    /// The child's name in the log, which names its log file too,
    /// `<name>.log` in its launch's log folder.
    pub log_name: &'a ProcessName,
}

/// The exit code a child is given when [`Contained::kill`] ends it: the
/// ASCII letters "KILL" read as a number, so a process ended this way is
/// told apart from one that exited on its own (0) or crashed (an
/// exception code such as `0xC0000005`).
pub const KILLED_EXIT_CODE: u32 = 0x4B49_4C4C;

/// How [`Contained::wait`] ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Waited {
    /// The process exited.
    Exited,
    /// The time ran out with the process still running.
    TimedOut,
}

/// A launched child: its job, which kills it when dropped.
pub struct Contained {
    /// Held so the kernel kills the process when this handle closes. Every
    /// ending, for any reason, closes it.
    pub job: OwnedHandle,
    /// The process handle; closing it only releases this reference.
    pub process: QueryHandle,
    /// The process's own id, for logs.
    pub pid: u32,
    /// What its launch was written by, and its end is.
    recorder: &'static Recorder,
    /// Whether dropping this value terminates the job, in a build
    /// instrumented for coverage: cleared by
    /// [`Contained::end_when_pipes_close`].
    #[cfg(coverage)]
    kill_on_drop: bool,
}

/// What reading a process's exit gave, by the one rule for "ended"
/// (`verbatim_windows_calls::ended`): a wait of zero on its handle, and its
/// exit code only once that is signalled.
#[derive(Debug)]
pub enum ExitRead {
    /// It runs.
    Running,
    /// It exited with this code.
    Exited(u32),
    /// It has exited, but its code could not be read.
    Unread(io::Error),
    /// The wait failed, which says nothing of whether it runs: each reader
    /// says what that leaves known.
    WaitFailed(io::Error),
}

impl ExitRead {
    /// What `process`, held open, says of its exit.
    #[must_use]
    pub(crate) fn of(process: &QueryHandle) -> Self {
        // Unrecorded: a held child's exit is its owner's own line.
        match ended::exit(&mut System, process) {
            Ok(Exit::Runs) => Self::Running,
            Ok(Exit::Exited(code)) => Self::Exited(code),
            Ok(Exit::CodeUnread(code)) => Self::Unread(hresult_error(code)),
            Ok(Exit::WaitFailed(code)) => Self::WaitFailed(hresult_error(code)),
        }
    }
}

/// The error an `HRESULT` names.
fn hresult_error(code: i32) -> io::Error {
    io::Error::other(windows::core::Error::from(windows::core::HRESULT(code)))
}

impl Contained {
    /// Waits up to `timeout` for the process to exit, and says whether it
    /// has: false when the time ran out or the wait failed.
    #[must_use]
    pub fn wait_for_exit(&self, timeout: std::time::Duration) -> bool {
        matches!(self.wait(timeout), Ok(Waited::Exited))
    }

    /// Waits up to `timeout` for the process to exit, and says how the wait
    /// ended.
    ///
    /// # Errors
    ///
    /// Returns the error when the wait itself fails.
    pub fn wait(&self, timeout: std::time::Duration) -> io::Result<Waited> {
        let milliseconds = wait_milliseconds(timeout);
        // SAFETY: the process handle this value owns, open for its life.
        let state =
            unsafe { WaitForSingleObject(HANDLE(self.process.as_raw_handle()), milliseconds) };
        if state == WAIT_OBJECT_0 {
            Ok(Waited::Exited)
        } else if state == WAIT_TIMEOUT {
            Ok(Waited::TimedOut)
        } else {
            Err(io::Error::last_os_error())
        }
    }

    /// Whether the process has exited, and with what code ([`ExitRead`]).
    #[must_use]
    pub fn exit(&self) -> ExitRead {
        ExitRead::of(&self.process)
    }

    /// Ends every process in the child's job with [`KILLED_EXIT_CODE`],
    /// and waits for the system to finish ending the child, so the kill is
    /// over when this returns. Dropping a `Contained` kills it too, but
    /// with whatever exit code the system gives a job closed under it; a
    /// kill made on purpose says so in the exit code. The wait has no
    /// bound, so it is made only on a thread where blocking is allowed.
    ///
    /// # Errors
    ///
    /// Returns the error if the job cannot be terminated.
    pub fn kill(&self, _: &MayBlock) -> io::Result<()> {
        self.terminate()?;
        // SAFETY: as in `wait_for_exit`; the process ends promptly once
        // its job is terminated.
        let _ = unsafe { WaitForSingleObject(HANDLE(self.process.as_raw_handle()), u32::MAX) };
        Ok(())
    }

    /// Ends every process in the child's job with [`KILLED_EXIT_CODE`],
    /// without waiting for them to end.
    ///
    /// # Errors
    ///
    /// Returns the error if the job cannot be terminated.
    pub fn terminate(&self) -> io::Result<()> {
        launch::end_job((&self.job, self.pid), KILLED_EXIT_CODE, self.recorder)
    }

    /// Lets the child go as its pipes close, for a child that exits by
    /// itself once its command pipe closes, such as a synthesizer host. In
    /// a build instrumented for coverage nothing kills it, so it exits on
    /// its own once the caller has closed its ends of the pipes, and writes
    /// its profile; its ending follows the
    /// pipes' closing whatever the timing, since nothing else ends it. In
    /// every other build this is a drop, which kills it.
    pub fn end_when_pipes_close(self) {
        #[cfg(coverage)]
        {
            let mut this = self;
            this.kill_on_drop = false;
        }
    }
}

/// In a build instrumented for coverage, whose jobs do not kill on close
/// ([`create_job`](crate::launch::create_job)), a drop ends the child as closing the job does in
/// every other build, with exit code 0, the code the system gives a
/// process ended by closing its kill-on-close job, so a drop is not
/// reported as a [`Contained::kill`]; but not after
/// [`Contained::end_when_pipes_close`].
#[cfg(coverage)]
impl Drop for Contained {
    fn drop(&mut self) {
        if !self.kill_on_drop {
            return;
        }
        // SAFETY: the job handle this value owns, open until this returns.
        let _ = unsafe { TerminateJobObject(HANDLE(self.job.as_raw_handle()), 0) };
    }
}
