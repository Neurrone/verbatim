//! Contained child processes: what Core launches outposts, the focus
//! listener, and synthesizer hosts with.
//!
//! A child is created inside a kill-on-close job object
//! (`PROC_THREAD_ATTRIBUTE_JOB_LIST`), so it is contained from its first
//! instruction, and dies when Core's job handle closes, whatever ends Core;
//! in a build instrumented for coverage it ends instead when its pipes
//! close, so it writes its profile.
//! Creation and containment are one step: a Core that dies while
//! launching a child cannot leave it outside a job, running or suspended.
//! It talks to Core over two pipes the caller makes, typically with
//! [`overlapped::pipe`], whose child ends it inherits; it inherits exactly
//! those and its log file, never another child's handles, so two launches
//! running at once cannot keep each other's pipes open. Those handles are
//! made non-inheritable and are inheritable only for the duration of the
//! `CreateProcessW` call that launches the child, so another process
//! creation elsewhere in Core that inherits every inheritable handle can
//! pick them up only if it runs at that same moment; Core creates
//! processes only through this module today, every one with a handle list.
//! The child makes its copies non-inheritable as it takes them
//! ([`inherited_pipe_handles`]), so no process it creates can hold its
//! pipes open after it exits either. Each child's
//! standard output and error go to a log file named for it in this
//! launch's log directory.
//!
//! The [`session`] module reads the calling process's own session, which
//! Verbatim and the test agent check before starting.
//!
//! What every end of Core's children shares lives here too: the launch arguments
//! ([`arguments`]), the processes held open by handle ([`held`]), a
//! child's start and end ([`child`]), and the alarm a thread waits on
//! ([`alarm`]).
//!
//! The [`panics`] module holds each process's one panic hook and its one
//! catch, `catching`, which marks the thread while an edge's body runs.
//! The [`crash`] module saves a crashed process's call stacks from its
//! parent: the link between the two, the exception filter, the snapshot and
//! the one thread that writes a process's dumps.
//! The [`error_reporting`] module sets whether Windows Error Reporting
//! handles a process's crashes.
//! The [`start_fault`] module reads a test's start fault, which each
//! process takes only under its own prefix.
//!
//! Tier: Windows-specific. It starts two threads of its own: the keyboard hook's, which `panics::KeyHookThread::spawn` starts to mark it, and the dump thread of a process that dumps, `crash::DumpWriter`'s; each caller owns the thread that reads or writes an end. Start reading at `launch`, then `transport` and `overlapped`.
//!
//! - Pipes have no name: a named pipe would need a descriptor, a label, the first-instance flag and a rule for the moment before the child opens its end, in which another process of the same user could connect first.
//! - Both ends are overlapped and none is wrapped in a `std::fs::File`, which aborts on an overlapped handle; a buffer is always asked for, since a zero buffer makes every write wait for its reader.
//! - A frame is written with one write and at most one write is in flight per pipe, so a frame never costs its reader a second wake and frames never interleave; a started frame is never cancelled, and a child never exits with a write in flight, since a frame cut part-way would make every later frame on a byte-mode pipe misread.
//! - An operation on a port-served end that completes at once is handled where it was issued, so it costs no wake; `PortReader::read_on` alone posts one for it, so that what waits on a `PortQueue` goes first.
//! - A thread that only moves messages, microseconds per wake, runs at `Highest` (`scheduling`), since a thread made ready at normal priority waits out a running normal-priority thread's quantum.
//! - A launch's log folder keeps the newest ten launches and any older one still running; each child appends to one file named for it, so a crashed child and its replacement share it.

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
        clippy::unwrap_used
    )
)]
// A wrapper crate: it wraps a Windows or C interface behind a safe API, so
// its unsafe code is allowed here and denied in every crate that uses it.
#![allow(unsafe_code)]

pub mod alarm;
pub mod arguments;
pub mod child;
pub mod clock;
pub mod crash;
pub mod error_reporting;
pub mod event;
pub mod guardian;
pub mod held;
mod inherited;
pub mod instance;
mod launch;
mod launch_logs;
pub mod link;
pub mod log;
pub mod overlapped;
pub mod panics;
pub mod port_queue;
pub mod recording;
pub mod run;
pub mod scheduling;
pub mod session;
pub mod signal;
pub mod start_fault;
pub mod transport;

use std::ffi::OsString;
use std::io;
use std::os::windows::io::{AsRawHandle, OwnedHandle};
use std::path::Path;

use windows::Win32::Foundation::{HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT};
use windows::Win32::System::JobObjects::TerminateJobObject;
use windows::Win32::System::Threading::WaitForSingleObject;

use log::ProcessName;
use run::Exit;
use verbatim_win32::process::QueryHandle;
use verbatim_win32::threads::MayBlock;

pub use inherited::{InheritedLink, InheritedPipes, inherited_pipe_handles, take_inherited_pipes};
pub use launch::{
    ChildEnds, Kept, KillOnClose, ReaderGiven, command_line, launch_kept, launch_with_ends,
};
pub use launch_logs::{launch_log_dir, make_launch_logs, write_errors_to};

// Every target Verbatim builds for has a `usize` at least as wide as a
// `u32`, which `usize_from` relies on.
const _: () = assert!(usize::BITS >= u32::BITS);

/// A handle's raw value for a Windows call.
pub(crate) fn raw(handle: &OwnedHandle) -> HANDLE {
    HANDLE(handle.as_raw_handle())
}

/// A `u32` from Windows (a byte count, a size or an attribute number) as a
/// `usize`, which holds every `u32` on the targets Verbatim builds for (a
/// compile-time check above); saturating at `usize::MAX` on any other.
pub(crate) fn usize_from(value: u32) -> usize {
    usize::try_from(value).unwrap_or(usize::MAX)
}

/// What to launch.
pub struct ChildSpec<'a> {
    /// The executable.
    pub exe: &'a Path,
    /// The command-line arguments, given the raw values of the child's two
    /// inherited pipe handles: the one it reads commands from, then the one
    /// it writes messages to.
    pub arguments: &'a dyn Fn(usize, usize) -> OsString,
    /// The child's name in the log, which names its log file too,
    /// `<name>.log` in [`launch_log_dir`].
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
    /// Whether dropping this value terminates the job, in a build
    /// instrumented for coverage: cleared by
    /// [`Contained::end_when_pipes_close`].
    #[cfg(coverage)]
    kill_on_drop: bool,
}

/// What reading a process's exit gave, by the one rule for "ended"
/// (`run::Exit`): a wait of zero on its handle, and its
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
    pub fn of(process: &QueryHandle) -> Self {
        match run::exit(process) {
            Exit::Runs => Self::Running,
            Exit::Exited(code) => Self::Exited(code),
            Exit::CodeUnread(code) => Self::Unread(hresult_error(code)),
            Exit::WaitFailed(code) => Self::WaitFailed(hresult_error(code)),
        }
    }
}

/// The error an `HRESULT` names.
fn hresult_error(code: i32) -> io::Error {
    io::Error::other(windows::core::Error::from(windows::core::HRESULT(code)))
}

impl Contained {
    /// Whether the process is known to have exited, by whatever means. A
    /// process that is being ended counts as exited only once the system
    /// has finished ending it; one whose wait fails is not known to have
    /// exited, and its wait for its exit says so.
    #[must_use]
    pub fn has_exited(&self) -> bool {
        run::exit(&self.process).ended()
    }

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
        let milliseconds = overlapped::wait_milliseconds(timeout);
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
        // SAFETY: the job handle this value owns, open for its life.
        unsafe { TerminateJobObject(HANDLE(self.job.as_raw_handle()), KILLED_EXIT_CODE) }
            .map_err(io::Error::other)?;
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
        launch::end_job(&self.job, KILLED_EXIT_CODE)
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

#[cfg(test)]
mod tests {
    use windows::Win32::Foundation::{GetHandleInformation, HANDLE_FLAG_INHERIT};

    use super::*;
    use crate::inherited::set_inheritable;
    use std::os::windows::io::IntoRawHandle;

    /// Whether `handle` is inheritable.
    fn is_inheritable(handle: &OwnedHandle) -> bool {
        let mut flags = 0u32;
        // SAFETY: an open handle; the call only reads its flags.
        unsafe { GetHandleInformation(HANDLE(handle.as_raw_handle()), &raw mut flags) }
            .expect("its flags");
        flags & HANDLE_FLAG_INHERIT.0 != 0
    }

    /// A child's inherited pipe ends arrive inheritable; taking them makes
    /// them not, so no process the child creates can hold its pipes open
    /// after it exits.
    #[test]
    fn a_childs_inherited_ends_are_not_inheritable_once_taken() {
        let (_core_in, child_in) =
            overlapped::pipe(overlapped::Flow::Outbound, 0, overlapped::End::Overlapped)
                .expect("a pipe");
        let (_core_out, child_out) =
            overlapped::pipe(overlapped::Flow::Inbound, 0, overlapped::End::Overlapped)
                .expect("a pipe");
        let raw = [
            HANDLE(child_in.as_raw_handle()),
            HANDLE(child_out.as_raw_handle()),
        ];
        set_inheritable(&raw, true).expect("made inheritable, as inherited");
        assert!(is_inheritable(&child_in) && is_inheritable(&child_out));
        let (pipe_in, pipe_out) = (
            child_in.into_raw_handle() as usize,
            child_out.into_raw_handle() as usize,
        );
        // SAFETY: both values are pipe handles this test owns, given up
        // above and owned by nothing else.
        let (reader, writer) = unsafe { inherited_pipe_handles(pipe_in, pipe_out) }.expect("taken");
        assert!(!is_inheritable(&reader));
        assert!(!is_inheritable(&writer));
    }

    /// A reader's line, parsed, names its pipes once: the safe take of
    /// what it names wraps two open pipes, and refuses values that name
    /// the same handle or no pipe, before wrapping either.
    #[test]
    fn a_readers_line_takes_only_the_open_pipes_it_names() {
        use arguments::rewrite::OutpostLine;
        let line = |text: String| {
            let (inherited, _) =
                OutpostLine::parse(text.split(' ').map(std::ffi::OsString::from).collect())
                    .expect("a reader's line");
            inherited.pipes
        };
        let (_core_in, child_in) =
            overlapped::pipe(overlapped::Flow::Outbound, 0, overlapped::End::Overlapped)
                .expect("a pipe");
        let (_core_out, child_out) =
            overlapped::pipe(overlapped::Flow::Inbound, 0, overlapped::End::Overlapped)
                .expect("a pipe");
        let named = |handle: &OwnedHandle| handle.as_raw_handle() as usize;
        let same = take_inherited_pipes(line(format!(
            "--pipe-in {} --pipe-out {} --generation 1.2",
            named(&child_in),
            named(&child_in)
        )))
        .expect_err("one handle named twice");
        assert!(same.to_string().contains("the same"), "{same}");
        let event = event::Event::new().expect("an event");
        let not_a_pipe = take_inherited_pipes(line(format!(
            "--pipe-in {} --pipe-out {} --generation 1.2",
            named(&child_in),
            event.raw().0 as usize
        )))
        .expect_err("an event is no pipe");
        assert!(
            not_a_pipe.to_string().contains("not an open pipe"),
            "{not_a_pipe}"
        );
        let given = line(format!(
            "--pipe-in {} --pipe-out {} --generation 1.2",
            child_in.into_raw_handle() as usize,
            child_out.into_raw_handle() as usize
        ));
        let (reader, writer) = take_inherited_pipes(given).expect("taken");
        assert!(!is_inheritable(&reader));
        assert!(!is_inheritable(&writer));
    }
}
