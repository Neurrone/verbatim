//! The one catch of a panic at an edge, and the marks of a thread that the
//! process's panic hook reads (`books/dev/src/explanation/design/containment.md`,
//! "What a panic ends").
//!
//! - [`catching`] runs an edge's body under `catch_unwind` and is the one
//!   writer of the thread's catching mark ([`Catching`]), which it restores
//!   on both paths. A debug build aborts there at a failed lock check
//!   ([`held_locks`](crate::held_locks)) that no panic hook has aborted at:
//!   the fallback for a process with no hook installed, as the event recorder
//!   and the API matrix's tests, which run handlers with none.
//! - [`KeyHookThread`] marks the keyboard hook's thread, the only thread
//!   installing the hook compiles on, which [`on_key_hook_thread`] reads.
//!
//! A logic crate cannot reach this one, so Core's thread is marked by one
//! `catching` around its whole run, and `serve_to_end`'s own catch inside
//! it hands the reducer to Core's end (Claude, 2026-12-20).

use std::any::Any;
use std::cell::Cell;
use std::marker::PhantomData;
use std::panic::AssertUnwindSafe;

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
        crate::held_locks::abort_if_lock_check(&*payload);
        Panicked { edge, payload }
    })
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

/// Whether this is the keyboard hook's thread ([`KeyHookThread::spawn`]).
#[must_use]
pub fn on_key_hook_thread() -> bool {
    KEY_HOOK.try_with(Cell::get).unwrap_or(false)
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
