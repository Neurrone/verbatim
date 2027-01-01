//! The one panic hook of a process
//! (`books/dev/src/explanation/design/containment.md`, "What a panic ends";
//! ADR 0010, "The guardian").
//!
//! - The catch is [`verbatim_win32::catching`]'s, whose marks of the thread
//!   the hook reads.
//! - [`install`], the first call of a process's `main`, sets the one panic
//!   hook, which captures the process's [`Policy`]. On every panic it writes
//!   logging's direct line on standard error, on the keyboard hook's thread
//!   with one raw write past std's lock, then the recording's `panic`
//!   line, naming the edge of the catch the panic unwinds to, or none,
//!   its backtrace captured before the lock is taken, waiting for the
//!   recorder's lock, so the line is definitive:
//!   written on every thread but one inside the recorder's locked section,
//!   which would wait for itself, and the keyboard hook's while another
//!   thread holds the lock, which never waits. On a catching thread it
//!   returns, so the panic unwinds to its `catching`; on any other it
//!   carries out the policy and never returns, so nothing unwinds there.
//! - A debug build aborts at a failed lock check
//!   (`verbatim_win32::held_locks`), since a program answered as panicked
//!   could still pass a scenario: in the hook, on every thread, before
//!   anything unwinds, so a debug run stops at the defect; and at
//!   `catching`, for a process with no hook installed. Neither returns, so the
//!   first of them that sees the panic aborts (Claude, 2026-12-20).
//! - On the keyboard hook's thread ([`verbatim_win32::catching::KeyHookThread`])
//!   the panic hook captures no backtrace and runs no crash handshake, since
//!   either would hold every key system-wide while the hook is installed.

use std::panic::PanicHookInfo;

use verbatim_protocol::peer::end::{CoreEnd, ReaderEnd};
use verbatim_recording::line::{Backtrace, PanicCatch};
use verbatim_recording::recorder::Waits;
use verbatim_win32::catching::{Catching, mark, on_key_hook_thread};
use verbatim_win32::ending::end_without_detach;

use crate::crash::{CrashReason, handshake};

/// What a panic on a thread that does not catch does, captured once by the
/// hook [`install`] sets.
#[derive(Clone, Copy, Debug)]
pub enum Policy {
    /// Core's: a panic anywhere ends Core, and the guardian restarts it.
    /// A catching thread runs the crash handshake, then unwinds to its
    /// catch; any other runs the handshake, then `release`, which asks
    /// Core's thread to send its unsent keys and end, and parks. On the
    /// keyboard hook's thread no handshake runs, and a panic outside a
    /// catch ends the process at once.
    Core {
        /// Core's release (`verbatim-core-shell`'s `core_exit`), for the
        /// thread that panicked.
        release: fn() -> !,
    },
    /// A reader's or a host's: a panic outside a catch runs the crash
    /// handshake, which a process with no link passes over, then ends the
    /// process with `ReaderEnd::Panicked`'s code. A caught one runs none: a
    /// process claims its crash record once, and a later crash needs it.
    Ends,
}

/// Sets the process's one panic hook, for `policy`. The first call of a
/// process's `main`.
pub fn install(policy: Policy) {
    std::panic::set_hook(Box::new(move |info| on_panic(policy, info)));
}

/// The panic hook.
fn on_panic(policy: Policy, info: &PanicHookInfo<'_>) {
    let key_hook = on_key_hook_thread();
    // The direct line, which depends on nothing the recorder holds, so a
    // panic inside the recorder is still told (ADR 0011); on the keyboard
    // hook's thread past std's lock on standard error.
    if key_hook {
        crate::log::write_panic_line_unlocked(info);
    } else {
        crate::log::write_panic_line(info);
    }
    let location = info.location().map_or_else(String::new, |location| {
        format!(
            "{}:{}:{}",
            location.file(),
            location.line(),
            location.column()
        )
    });
    let catch = match mark() {
        Catching::Inside { edge } => PanicCatch::Caught {
            edge: edge.to_owned(),
        },
        Catching::Outside => PanicCatch::Uncaught,
    };
    let message = info.payload_as_str().unwrap_or("Box<dyn Any>");
    verbatim_recording::recorder::panicked(
        (message, &location),
        catch,
        || {
            if key_hook {
                Backtrace::NotCaptured
            } else {
                Backtrace::Captured(std::backtrace::Backtrace::force_capture().to_string())
            }
        },
        if key_hook {
            Waits::Never
        } else {
            Waits::ForTheLock
        },
    );
    verbatim_win32::held_locks::abort_if_lock_check(info.payload());
    match (mark(), policy) {
        (Catching::Inside { .. }, Policy::Ends) => {}
        (Catching::Inside { .. }, Policy::Core { .. }) => {
            if !key_hook {
                handshake(CrashReason::Panicked);
            }
        }
        (Catching::Outside, Policy::Ends) => {
            handshake(CrashReason::Panicked);
            end_without_detach(ReaderEnd::Panicked.code());
        }
        (Catching::Outside, Policy::Core { release }) => {
            if key_hook {
                end_without_detach(CoreEnd::Panicked.code());
            }
            handshake(CrashReason::Panicked);
            release()
        }
    }
}
