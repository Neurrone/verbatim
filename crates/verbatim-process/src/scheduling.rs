//! How Verbatim's processes and its latency-critical threads ask to be
//! scheduled, under whatever power plan the machine has (Dickson's decision
//! of 2026-10-08).
//!
//! - The threads that only move messages as an event crosses processes run
//!   at a raised priority ([`prioritize_current_thread`]), so a thread made
//!   ready by a pipe pre-empts the normal-priority threads of whatever
//!   application is busy rather than waiting out their quantum. They do
//!   microseconds of work per message and block between messages. Each
//!   caller names its level in one constant of its own. Measured on
//!   2026-10-13, this took verbatim.exe's own stage's maximum from about 4 ms to under
//!   half a millisecond, with no measurable change in processor time or
//!   wake-ups; raising the threads that compute did not pay, and is not
//!   done.
//! - No thread runs below normal priority: while every processor has normal
//!   work, it runs only as Windows' own boost of a starved thread comes,
//!   seconds apart, and each has someone who waits for it at some time.
//! - Power throttling is left to Windows: opting out keeps a process on
//!   fast cores at full clocks, which costs energy for every unit of work,
//!   and the same measurement found no latency gain from it.
//!
//! Timer resolution is not raised: nothing on the relay's path waits on a
//! timer.

use std::io;
use std::os::windows::io::AsRawHandle as _;
use std::thread::JoinHandle;

use verbatim_log::{self as log, Category};
use verbatim_recording::recorder::Recorder;
use verbatim_windows_calls::api::passed::SchedulerApi;
use verbatim_windows_calls::api::{Live, Misses, Recorded};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Threading::{
    AvSetMmThreadCharacteristicsW, GetCurrentThread, GetThreadPriority, SetThreadPriority,
    THREAD_PRIORITY, THREAD_PRIORITY_HIGHEST,
};
use windows::core::HSTRING;

/// A thread's priority within its process's normal priority class.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThreadPriority {
    /// Base priority 10: above other programs' normal threads, and below
    /// those Windows has boosted further, the window manager's among them.
    Highest,
}

impl ThreadPriority {
    /// The value it is set by.
    const fn value(self) -> THREAD_PRIORITY {
        match self {
            ThreadPriority::Highest => THREAD_PRIORITY_HIGHEST,
        }
    }
}

/// Runs the calling thread at `priority`, for a thread an event waits on
/// as it crosses processes. Dynamic priority boosts stay on.
///
/// # Errors
///
/// Returns the error if Windows refuses the request.
pub fn prioritize_current_thread(priority: ThreadPriority) -> io::Result<()> {
    // SAFETY: returns a pseudo-handle and has no preconditions.
    let thread = unsafe { GetCurrentThread() };
    // SAFETY: the pseudo-handle of the calling thread.
    unsafe { SetThreadPriority(thread, priority.value()) }.map_err(io::Error::other)
}

/// Registers the calling thread, which plays `role` and renders audio, with the
/// Multimedia Class Scheduler Service as its "Pro Audio" task, for its life: the
/// service schedules it ahead of ordinary work so that a small device buffer stays fed
/// while the system is busy. Written by `recorder`; a refusal is logged as
/// [`prioritize_role`]'s is.
pub fn render_audio(role: &str, recorder: &'static Recorder) {
    if let Err(error) = join("Pro Audio", recorder) {
        log::warning!(Category::Processes, %error, role, "a thread keeps its priority");
    }
}

/// Registers the calling thread with the scheduler's task `task`.
fn join(task: &str, recorder: &'static Recorder) -> io::Result<()> {
    Recorded::new(Raw, recorder).join(task.to_owned())
}

/// The live call.
struct Raw;

impl Misses for Raw {
    type Miss = std::convert::Infallible;
}

impl Live for Raw {}

impl SchedulerApi for Raw {
    fn join(&mut self, task: String) -> io::Result<()> {
        let mut task_index = 0u32;
        // SAFETY: a task's name and an out-pointer, both of which outlive the call. The
        // handle it returns is never reverted: the registration lasts the thread's life.
        unsafe { AvSetMmThreadCharacteristicsW(&HSTRING::from(task), &raw mut task_index) }
            .map(|_| ())
            .map_err(io::Error::from)
    }
}

/// [`prioritize_current_thread`] for the thread playing `role`, logging a
/// refusal as a warning: the thread then runs as it was, which is correct,
/// only less prompt.
pub fn prioritize_role(role: &str, priority: ThreadPriority) {
    if let Err(error) = prioritize_current_thread(priority) {
        log::warning!(Category::Processes, %error, role, ?priority, "a thread keeps its priority");
    }
}

/// Runs `thread` at the calling thread's own priority, just before the
/// caller waits for it: a waiter held up by a thread below its own priority
/// waits while every processor has other work. A refusal is logged as
/// [`prioritize_role`]'s is.
pub fn lend_priority<T>(role: &str, thread: &JoinHandle<T>) {
    set(role, thread, THREAD_PRIORITY(own_priority()));
}

/// The calling thread's priority level, as `GetThreadPriority` gives it.
#[must_use]
pub fn own_priority() -> i32 {
    // SAFETY: returns a pseudo-handle and has no preconditions.
    let own = unsafe { GetCurrentThread() };
    // SAFETY: the pseudo-handle of the calling thread, whose priority it may
    // always read.
    unsafe { GetThreadPriority(own) }
}

/// Runs `thread` at `priority`, logging a refusal as a warning.
fn set<T>(role: &str, thread: &JoinHandle<T>, priority: THREAD_PRIORITY) {
    let handle = HANDLE(thread.as_raw_handle());
    // SAFETY: `thread` holds its handle open, with every right to it.
    if let Err(error) = unsafe { SetThreadPriority(handle, priority) } {
        log::warning!(
            Category::Processes,
            %error, role, priority = priority.0, "a thread keeps its priority"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_prioritized_thread_runs_at_its_priority() {
        std::thread::spawn(|| {
            prioritize_current_thread(ThreadPriority::Highest).expect("prioritized");
            assert_eq!(own_priority(), THREAD_PRIORITY_HIGHEST.0);
        })
        .join()
        .expect("the thread ran");
    }

    /// The audio render thread's role registers it with the Multimedia
    /// Class Scheduler Service's "Pro Audio" task, which Windows accepts.
    #[test]
    fn a_pro_audio_thread_is_registered_with_its_task() {
        std::thread::spawn(|| {
            join("Pro Audio", verbatim_recording::recorder::unrecorded()).expect("registered");
        })
        .join()
        .expect("the thread ran");
    }
}
