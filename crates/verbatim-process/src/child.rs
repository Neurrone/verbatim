//! What every child process Verbatim launches does as it starts and ends:
//! reporting an error to standard error without panicking
//! ([`report_error!`](crate::report_error)), and ending without running
//! DLLs' detach code ([`end_without_detach`]), having written its coverage
//! profile first in an instrumented build ([`write_coverage_profile`]).
//! The outpost and the focus listener both use them.

/// Writes a line to standard error, as `eprintln!` does, but in one write,
/// since the guardian's, Core's and the recording process's lines share one
/// file, and ignoring a failed write instead of panicking: a full disk or a
/// closed pipe under redirected output must not take the process down.
#[macro_export]
macro_rules! report_error {
    ($($arg:tt)*) => {{
        use std::io::Write as _;
        let line = ::std::format!("{}\n", ::std::format_args!($($arg)*));
        let _ = ::std::io::stderr().write_all(line.as_bytes());
    }};
}

/// Ends this process with `code` at once, with `TerminateProcess` rather
/// than by returning from `main`, so no DLL's process-detach code runs:
/// `UIAutomationCore.dll`'s sometimes hangs or crashes in a process that has
/// used UIA as a client (`books/dev/src/explanation/architecture.md`, "Process
/// lifetime"). The caller decides what is done first: a reader's clean end
/// finishes every call and removes every handler and hook, but leaves the
/// objects its root holds unreleased and the apartment unleft, since the
/// process's end frees them; a defect or a panic ends the process with
/// nothing done first. What is written to standard error is not buffered,
/// while a line the log still queues is lost unless `log::finish` was called.
#[expect(
    clippy::exit,
    reason = "the child processes' one exit path, taken only when TerminateProcess fails"
)]
pub fn end_without_detach(code: u32) -> ! {
    use windows::Win32::System::Threading::{GetCurrentProcess, TerminateProcess};
    write_coverage_profile();
    // SAFETY: the calling process's pseudo-handle, which needs no closing.
    let this_process = unsafe { GetCurrentProcess() };
    // SAFETY: ends the calling process.
    let ended = unsafe { TerminateProcess(this_process, code) };
    // Unreachable unless the call failed; exit the ordinary way then.
    report_error!("the process could not end itself ({ended:?}); exiting normally");
    std::process::exit(i32::try_from(code).unwrap_or(1))
}

/// Writes this process's coverage profile now, in a build instrumented for
/// coverage (`cfg(coverage)`, which cargo-llvm-cov sets), and does nothing
/// in any other build. The profile runtime writes it at exit, which a
/// process ending with `TerminateProcess` never reaches, so such a process
/// calls this first (`books/dev/src/how-to/coverage.md`).
pub fn write_coverage_profile() {
    #[cfg(coverage)]
    {
        unsafe extern "C" {
            /// The LLVM profile runtime's write of the profile to the file
            /// `LLVM_PROFILE_FILE` names; nonzero when it failed.
            fn __llvm_profile_write_file() -> std::ffi::c_int;
        }
        // SAFETY: the runtime is linked into every instrumented binary, and
        // its write takes no arguments and may be called at any time.
        let failed = unsafe { __llvm_profile_write_file() };
        if failed != 0 {
            report_error!("the coverage profile could not be written ({failed})");
        }
    }
}
