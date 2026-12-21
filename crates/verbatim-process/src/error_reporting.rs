//! Whether Windows Error Reporting handles this process's crashes: the
//! process's error mode, `SEM_NOGPFAULTERRORBOX`. With it, a process that
//! fails fast ends at once and Windows writes nothing of it; without it,
//! Windows holds the dead process for 2 to 4 seconds, with no speech, while
//! it writes its report, its log entry and, where `LocalDumps` asks, its dump.
//!
//! A process inherits its parent's mode and may replace it, as wxWidgets'
//! start does Core's, so the guardian sets its own, Core and each reader set
//! theirs where they install their exception filter
//! ([`install_exception_filter`](crate::guardian::page::crash::install_exception_filter)),
//! and the GUI's start puts Core's back. The synthesizer host sets none and
//! keeps the mode Core had as it launched it. Core, once it has read the settings,
//! and each reader, told by its command line, which Core writes, then
//! [`follow`] the setting `windows_crash_dumps`.

use windows::Win32::System::Diagnostics::Debug::{
    GetErrorMode, SEM_NOGPFAULTERRORBOX, SetErrorMode, THREAD_ERROR_MODE,
};

/// Keeps Windows Error Reporting from this process and from every process
/// it starts that does not replace its error mode.
pub fn keep_away() {
    set(mode() | SEM_NOGPFAULTERRORBOX);
}

/// Follows the setting `windows_crash_dumps`: on, leaves this process's
/// crashes to Windows Error Reporting, and those of every process it starts
/// that does not call [`keep_away`]; off, keeps them away.
pub fn follow(windows_crash_dumps: bool) {
    if windows_crash_dumps {
        set(THREAD_ERROR_MODE(mode().0 & !SEM_NOGPFAULTERRORBOX.0));
    } else {
        keep_away();
    }
}

fn mode() -> THREAD_ERROR_MODE {
    // SAFETY: no arguments; reads this process's error mode.
    THREAD_ERROR_MODE(unsafe { GetErrorMode() })
}

fn set(mode: THREAD_ERROR_MODE) {
    // SAFETY: no pointers; sets this process's error mode.
    unsafe { SetErrorMode(mode) };
}
