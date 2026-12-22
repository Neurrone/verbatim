//! One catch and one panic hook per process (containment's design,
//! section 1.2; ADR 0010, "The guardian").
//!
//! - [`catching`] runs an edge's body under `catch_unwind` and is the one
//!   writer of the thread's catching mark ([`Catching`]), which it restores
//!   on both paths.
//! - [`install`], the first call of a process's `main`, sets the one panic
//!   hook, which captures the process's [`Policy`]. On every panic it writes
//!   logging's direct line on standard error, on the keyboard hook's thread
//!   with one raw write past std's lock, then the recording's `panic`
//!   line, naming the edge of the catch the panic unwinds to, or none,
//!   its backtrace captured before the lock is taken, waiting for the
//!   recorder's lock, so the line is definitive:
//!   written on every thread but one inside the recorder's locked section,
//!   which would wait for itself, and the keyboard hook's or a segment
//!   thread's while another thread holds the lock, which never wait. A
//!   segment thread's first sets its log's backlog to `Failed`
//!   (`recording::segments`), since a writer holding the lock may be
//!   waiting for it. On a catching thread it
//!   returns, so the panic unwinds to its `catching`; on any other it
//!   carries out the policy and never returns, so nothing unwinds there.
//! - A debug build aborts at a failed lock check
//!   (`verbatim_win32::held_locks`), since a program answered as panicked
//!   could still pass a scenario: in the hook, on every thread, before
//!   anything unwinds, so a debug run stops at the defect; and at
//!   `catching`, the fallback for a process with no hook installed, as the
//!   event recorder and the API matrix's tests, which run handlers with
//!   none. Neither returns, so the first of them that sees the panic aborts
//!   (Claude, 2026-12-20).
//! - [`KeyHookThread`] marks the keyboard hook's thread, the only thread
//!   installing the hook compiles on. There the panic hook captures no
//!   backtrace and runs no crash handshake, since either would hold every
//!   key system-wide while the hook is installed.
//!
//! A logic crate cannot reach this one, so Core's thread is marked by one
//! `catching` around its whole run, and `serve_to_end`'s own catch inside
//! it hands the reducer to Core's end (Claude, 2026-12-20).

use std::any::Any;
use std::cell::Cell;
use std::marker::PhantomData;
use std::panic::{AssertUnwindSafe, PanicHookInfo};

use verbatim_protocol::peer::end::{CoreEnd, ReaderEnd};
use verbatim_recording::line::{Backtrace, PanicCatch};
use verbatim_recording::recorder::Waits;

use crate::child::end_without_detach;
use crate::crash::{CrashReason, handshake};

/// Whether a thread is inside [`catching`], one thread-local value that
/// only `catching` writes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Catching {
    /// No `catching` is running on the thread: a panic carries out the
    /// process's policy.
    Outside,
    /// The innermost `catching` running on the thread, for this edge: a
    /// panic unwinds to it.
    Inside {
        /// The edge's name.
        edge: &'static str,
    },
}

thread_local! {
    /// The thread's catching mark.
    static MARK: Cell<Catching> = const { Cell::new(Catching::Outside) };
    /// Whether this is the keyboard hook's thread, set once at its start
    /// by [`KeyHookThread::spawn`].
    static KEY_HOOK: Cell<bool> = const { Cell::new(false) };
}

/// The thread's catching mark now. Both locals are `const` and need no
/// drop, so they stay readable while the thread's other locals are
/// destroyed; `try_with` only keeps a read in the hook from panicking.
#[must_use]
pub fn mark() -> Catching {
    MARK.try_with(Cell::get).unwrap_or(Catching::Outside)
}

/// A panic caught by [`catching`] at `edge`.
pub struct Panicked {
    /// The edge whose body panicked.
    pub edge: &'static str,
    /// The panic's payload.
    pub payload: Box<dyn Any + Send>,
}

impl Panicked {
    /// The payload's message, when it is text.
    #[must_use]
    pub fn message(&self) -> Option<&str> {
        self.payload
            .downcast_ref::<&str>()
            .copied()
            .or_else(|| self.payload.downcast_ref::<String>().map(String::as_str))
    }
}

impl std::fmt::Debug for Panicked {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Panicked")
            .field("edge", &self.edge)
            .field("message", &self.message())
            .finish_non_exhaustive()
    }
}

/// Runs `body`, the body of the edge `edge`, catching a panic in it. While
/// it runs, the thread's mark is `Inside { edge }`, so the panic hook lets
/// a panic unwind to here; the mark before is restored once
/// `catch_unwind` returns, on both paths. The caller trusts nothing `body`
/// borrowed after a panic but to end it, so `body` is not asked to be
/// unwind-safe. A debug build aborts here at a failed lock check, which
/// only a process with no hook installed reaches (the module's docs).
///
/// # Errors
///
/// `body` panicked.
pub fn catching<T>(edge: &'static str, body: impl FnOnce() -> T) -> Result<T, Panicked> {
    let before = mark();
    // Never refused, since the mark needs no drop (`mark`).
    let _ = MARK.try_with(|mark| mark.set(Catching::Inside { edge }));
    let ran = std::panic::catch_unwind(AssertUnwindSafe(body));
    let _ = MARK.try_with(|mark| mark.set(before));
    ran.map_err(|payload| {
        verbatim_win32::held_locks::abort_if_lock_check(&*payload);
        Panicked { edge, payload }
    })
}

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
    let key_hook = KEY_HOOK.try_with(Cell::get).unwrap_or(false);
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
    // On a segment thread, before anything could wait for the recorder's
    // lock: a writer holding it may be waiting for this thread.
    let segments = crate::recording::segments::fail_on_panic(message);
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
        if key_hook || segments {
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

/// The keyboard hook's thread, by the only token that marks it: made at
/// that thread's start by [`KeyHookThread::spawn`], and neither `Send` nor
/// `Sync`, so it stays the thread's own. Installing the keyboard hook
/// (`verbatim_input_windows::install_keyboard_hook`) takes it by
/// reference, so the hook is installed only on a thread `spawn` marked.
#[derive(Debug)]
pub struct KeyHookThread {
    _thread: PhantomData<*const ()>,
}

impl KeyHookThread {
    /// Starts the keyboard hook's thread, named `name`, marking it before
    /// `body` runs with its token.
    ///
    /// # Errors
    ///
    /// The thread could not start.
    pub fn spawn<T: Send + 'static>(
        name: &str,
        body: impl FnOnce(Self) -> T + Send + 'static,
    ) -> std::io::Result<std::thread::JoinHandle<T>> {
        std::thread::Builder::new()
            .name(name.to_owned())
            .spawn(move || {
                KEY_HOOK.with(|marked| marked.set(true));
                body(Self {
                    _thread: PhantomData,
                })
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{Catching, catching, mark};

    /// The mark is `Inside` while a body runs, and what it was before once
    /// `catching` returns, after a body that returns and after one that
    /// panics, inside another catch as at a thread's top.
    #[test]
    fn the_mark_is_restored_after_both_paths() {
        assert_eq!(mark(), Catching::Outside);
        let inner = catching("outer", || {
            assert_eq!(mark(), Catching::Inside { edge: "outer" });
            let returned = catching("returns", mark);
            assert_eq!(returned.unwrap(), Catching::Inside { edge: "returns" });
            assert_eq!(mark(), Catching::Inside { edge: "outer" });
            let panicked = catching("panics", || -> () { panic!("on purpose") });
            let panicked = panicked.unwrap_err();
            assert_eq!(panicked.edge, "panics");
            assert_eq!(panicked.message(), Some("on purpose"));
            mark()
        });
        assert_eq!(inner.unwrap(), Catching::Inside { edge: "outer" });
        assert_eq!(mark(), Catching::Outside);
        let panicked = catching("top", || -> () { panic!("at the top") });
        assert_eq!(panicked.unwrap_err().edge, "top");
        assert_eq!(mark(), Catching::Outside);
    }
}
