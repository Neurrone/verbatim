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
use windows::Win32::Foundation::HANDLE;
use windows::Win32::System::Threading::{
    AvSetMmThreadCharacteristicsW, GetCurrentThread, GetThreadPriority, SetThreadPriority,
    THREAD_PRIORITY, THREAD_PRIORITY_ABOVE_NORMAL, THREAD_PRIORITY_BELOW_NORMAL,
    THREAD_PRIORITY_HIGHEST, THREAD_PRIORITY_NORMAL, THREAD_PRIORITY_TIME_CRITICAL,
};
use windows::core::{PCWSTR, w};

/// A thread's priority within its process's normal priority class.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThreadPriority {
    /// Base priority 7: only while no normal thread wants the processor.
    BelowNormal,
    /// Base priority 8, as every thread starts.
    Normal,
    /// Base priority 9.
    AboveNormal,
    /// Base priority 10: above the foreground application's boosted
    /// threads.
    Highest,
    /// Base priority 15, the highest outside the real-time class.
    TimeCritical,
    /// Registered with the Multimedia Class Scheduler Service as its
    /// "Pro Audio" task, for the thread that renders audio, which the
    /// service schedules ahead of ordinary work so that a small device
    /// buffer stays fed while the system is busy. The thread keeps the
    /// registration for its life.
    ProAudio,
}

/// How a [`ThreadPriority`] is set.
enum Setting {
    /// A priority within the normal class, set on the thread.
    Priority(THREAD_PRIORITY),
    /// A task of the Multimedia Class Scheduler Service's, by name, which
    /// sets the thread's priority itself.
    Task(PCWSTR),
}

impl ThreadPriority {
    /// How it is set.
    fn setting(self) -> Setting {
        match self {
            ThreadPriority::BelowNormal => Setting::Priority(THREAD_PRIORITY_BELOW_NORMAL),
            ThreadPriority::Normal => Setting::Priority(THREAD_PRIORITY_NORMAL),
            ThreadPriority::AboveNormal => Setting::Priority(THREAD_PRIORITY_ABOVE_NORMAL),
            ThreadPriority::Highest => Setting::Priority(THREAD_PRIORITY_HIGHEST),
            ThreadPriority::TimeCritical => Setting::Priority(THREAD_PRIORITY_TIME_CRITICAL),
            ThreadPriority::ProAudio => Setting::Task(w!("Pro Audio")),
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
    match priority.setting() {
        Setting::Priority(value) => {
            // SAFETY: returns a pseudo-handle and has no preconditions.
            let thread = unsafe { GetCurrentThread() };
            // SAFETY: the pseudo-handle of the calling thread.
            unsafe { SetThreadPriority(thread, value) }.map_err(io::Error::other)
        }
        Setting::Task(task) => {
            let mut task_index = 0u32;
            // SAFETY: a constant task name and a valid out-pointer. The
            // handle it returns is never reverted: the registration lasts
            // the thread's life.
            unsafe { AvSetMmThreadCharacteristicsW(task, &raw mut task_index) }
                .map(|_| ())
                .map_err(io::Error::other)
        }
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

/// Runs `thread`, which works in the background until its owner waits for
/// it, below normal priority: while every processor has normal work, it runs
/// only as Windows' own boost of a starved thread comes, seconds apart. Its
/// owner sets it, so that a later [`lend_priority`] is never undone by the
/// thread's own start. A refusal is logged as [`prioritize_role`]'s is.
pub fn put_in_background<T>(role: &str, thread: &JoinHandle<T>) {
    set(role, thread, THREAD_PRIORITY_BELOW_NORMAL);
}

/// Runs `thread` at the calling thread's own priority, just before the
/// caller waits for it: a waiter held up by a thread below normal priority
/// waits for seconds while every processor has other work (measured
/// 2026-12-22). A refusal is logged as [`prioritize_role`]'s is.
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
            prioritize_current_thread(ThreadPriority::ProAudio).expect("registered");
        })
        .join()
        .expect("the thread ran");
    }
}
