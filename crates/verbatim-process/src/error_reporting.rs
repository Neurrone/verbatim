//! Whether Windows Error Reporting handles this process's crashes: the
//! process's error mode, `SEM_NOGPFAULTERRORBOX`. With it, a process that
//! fails fast ends at once and Windows writes nothing of it; without it,
//! Windows holds the dead process for 2 to 4 seconds, with no speech, while
//! it writes its report, its log entry and, where `LocalDumps` asks, its dump.
//!
//! A process inherits its parent's mode. The guardian chooses its own with
//! [`keep_away`], and Core and each reader theirs where they install their
//! exception filter
//! ([`install_exception_filter`](crate::crash::install_exception_filter)).
//! Core, once it has read the settings, and each reader, told by its command
//! line, which Core writes, then [`follow`] the setting
//! `windows_crash_dumps`. The synthesizer host and the recording process
//! choose none and keep the mode their parent had as it launched them.
//!
//! The mode is one value for the whole process, and other code replaces it:
//! wxWidgets' start, for good, and `CreateProcessW`, for a few milliseconds
//! while Windows looks up a program file it has not started before: 1.3 to 2.6
//! measured in Core, and once 38 on GitHub's ARM64 machine. A crash in that
//! time could be taken from the guardian, which is accepted (Dickson,
//! 2026-12-25). Two
//! launches at once can then each put back what the other set, which loses
//! the choice for good. So what may have replaced the mode is followed, on
//! its own thread, by [`hold`], which applies the choice again: whatever the
//! order, the last write is a choice's. The choice is kept here and never
//! read back from the mode, which may be another thread's for the moment.

use std::sync::{Mutex, MutexGuard, PoisonError};

use windows::Win32::System::Diagnostics::Debug::{
    GetErrorMode, SEM_NOGPFAULTERRORBOX, SetErrorMode, THREAD_ERROR_MODE,
};

/// Who handles this process's crashes that run no filter.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Handling {
    /// No one: the process ends at once.
    KeptAway,
    /// Windows Error Reporting.
    Windows,
}

/// What this process chose, or none in one that keeps the mode it inherited.
static CHOSEN: Mutex<Option<Handling>> = Mutex::new(None);

/// Keeps Windows Error Reporting from this process and from every process
/// it starts that does not replace its error mode.
pub fn keep_away() {
    choose(Handling::KeptAway);
}

/// Follows the setting `windows_crash_dumps`: on, leaves this process's
/// crashes to Windows Error Reporting, and those of every process it starts
/// that does not call [`keep_away`]; off, keeps them away.
pub fn follow(windows_crash_dumps: bool) {
    if windows_crash_dumps {
        choose(Handling::Windows);
    } else {
        keep_away();
    }
}

/// Applies this process's choice again, called by the thread that ran what
/// may have replaced the error mode, straight after it. Does nothing in a
/// process that chose none.
pub fn hold() {
    let chosen = chosen();
    if let Some(handling) = *chosen {
        apply(handling);
    }
}

/// Makes `handling` this process's choice and applies it, under the
/// choice's lock, so that no [`hold`] applies an earlier one after it.
fn choose(handling: Handling) {
    let mut chosen = chosen();
    *chosen = Some(handling);
    apply(handling);
}

fn chosen() -> MutexGuard<'static, Option<Handling>> {
    CHOSEN.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Sets `handling`'s bit of the mode, leaving the others.
fn apply(handling: Handling) {
    set(match handling {
        Handling::KeptAway => mode() | SEM_NOGPFAULTERRORBOX,
        Handling::Windows => THREAD_ERROR_MODE(mode().0 & !SEM_NOGPFAULTERRORBOX.0),
    });
}

fn mode() -> THREAD_ERROR_MODE {
    // SAFETY: no arguments; reads this process's error mode.
    THREAD_ERROR_MODE(unsafe { GetErrorMode() })
}

fn set(mode: THREAD_ERROR_MODE) {
    // SAFETY: no pointers; sets this process's error mode.
    unsafe { SetErrorMode(mode) };
}
