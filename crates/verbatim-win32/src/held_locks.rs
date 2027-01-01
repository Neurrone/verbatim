//! The debug-build check that no call into an application is made while
//! the calling thread holds a [`CheckedLock`], the lock type of
//! `verbatim-uia`'s shared state.
//!
//! Each thread keeps a record of eight slots, each empty or holding the
//! place a lock was taken. [`CheckedLock::lock`] fills the first empty slot
//! as it takes the lock ([`hold`]), and its guard empties that slot as it is
//! dropped, so the record is right whatever order guards drop in. The
//! backends count their calls into an application as they make them
//! (`crate::calls::count`), and the count calls [`check`]; adding and removing
//! event handlers is not counted, so nothing checks it. A check that finds a slot filled writes a
//! message naming what was made and every lock held to standard error and
//! the log, then panics with a payload of its own type ([`LockHeldAcrossCall`]); in
//! debug builds `verbatim_process_record::panics` aborts the process when the
//! payload is this one ([`abort_if_lock_check`]), in the panic hook before
//! anything unwinds, or at the catch that takes it in a process with no
//! hook, so no caught panic hides it.
//!
//! In release builds nothing is recorded and nothing is checked: [`hold`]
//! and [`check`] do nothing.

use std::any::Any;
use std::panic::Location;

#[cfg(debug_assertions)]
use verbatim_log::{self as log, Category};

/// How many locks one thread may hold at once; a ninth fails the check.
#[cfg(debug_assertions)]
const SLOTS: usize = 8;

#[cfg(debug_assertions)]
thread_local! {
    /// Where each lock the thread holds was taken, by slot.
    static HELD: std::cell::Cell<[Option<&'static Location<'static>>; SLOTS]> =
        const { std::cell::Cell::new([None; SLOTS]) };
}

/// The panic payload of a failed check, whose message has already been
/// written to standard error and the log.
#[derive(Debug)]
pub struct LockHeldAcrossCall {
    /// What was made, and where each lock held was taken.
    pub message: String,
}

/// One lock the thread holds, recorded in its slot until dropped.
#[must_use = "the slot is emptied when this is dropped"]
pub struct Held {
    #[cfg(debug_assertions)]
    slot: usize,
}

/// Records that the calling thread now holds a lock taken at `at`, in the
/// first empty slot. A ninth lock held at once fails as a check does.
pub fn hold(at: &'static Location<'static>) -> Held {
    #[cfg(debug_assertions)]
    {
        let slot = HELD
            .try_with(|held| {
                let mut slots = held.get();
                let (slot, entry) = slots
                    .iter_mut()
                    .enumerate()
                    .find(|(_, entry)| entry.is_none())?;
                *entry = Some(at);
                held.set(slots);
                Some(slot)
            })
            .ok();
        match slot {
            Some(Some(slot)) => Held { slot },
            // The thread's locals are being destroyed: nothing is recorded.
            None => Held { slot: SLOTS },
            Some(None) => fail(format!(
                "a ninth lock taken at {} while the thread holds eight, taken at {}",
                place(at),
                places(&held_places())
            )),
        }
    }
    #[cfg(not(debug_assertions))]
    {
        let _ = at;
        Held {}
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        // A guard taken or dropped while the thread's locals are being
        // destroyed, whose slot is `SLOTS`, does nothing.
        #[cfg(debug_assertions)]
        let _ = HELD.try_with(|held| {
            let mut slots = held.get();
            if let Some(entry) = slots.get_mut(self.slot) {
                *entry = None;
                held.set(slots);
            }
        });
    }
}

/// Where each lock the calling thread holds was taken.
#[cfg(debug_assertions)]
fn held_places() -> Vec<&'static Location<'static>> {
    HELD.try_with(|held| held.get().into_iter().flatten().collect())
        .unwrap_or_default()
}

/// `at` as `file:line`.
#[cfg(debug_assertions)]
fn place(at: &Location<'_>) -> String {
    format!("{}:{}", at.file(), at.line())
}

/// `places`, each as `file:line`, separated by commas.
#[cfg(debug_assertions)]
fn places(places: &[&'static Location<'static>]) -> String {
    places
        .iter()
        .map(|at| place(at))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Checks, in debug builds, that the calling thread holds no
/// [`CheckedLock`] as it makes `what`, a call into an application; fails as
/// the module says if it does.
#[track_caller]
pub fn check(what: &str) {
    #[cfg(debug_assertions)]
    {
        let held = held_places();
        if !held.is_empty() {
            fail(format!(
                "{what} at {} while the thread holds the locks taken at {}",
                place(Location::caller()),
                places(&held)
            ));
        }
    }
    #[cfg(not(debug_assertions))]
    let _ = what;
}

/// Writes `message` to standard error and the log, then panics with it as
/// a [`LockHeldAcrossCall`], since the default panic hook prints a payload
/// of any type but a string as `Box<dyn Any>`.
#[cfg(debug_assertions)]
#[expect(
    clippy::panic,
    reason = "the debug-build lock check fails by panicking, by design, so the caught payload ends the process"
)]
fn fail(message: String) -> ! {
    eprintln!("the lock check failed: {message}");
    log::defect!(Category::General, "the lock check failed: {message}");
    std::panic::panic_any(LockHeldAcrossCall { message })
}

/// Ends the process, in debug builds, when `payload`, a panic's where it
/// stops, is a failed check's, whose message is already in
/// standard error and the log: a program answered as panicked could still
/// pass a scenario, and only the process's end is seen by every test and
/// run.
pub fn abort_if_lock_check(payload: &(dyn Any + Send)) {
    #[cfg(debug_assertions)]
    if payload.is::<LockHeldAcrossCall>() {
        std::process::abort();
    }
    #[cfg(not(debug_assertions))]
    let _ = payload;
}

/// A lock whose holding is recorded ([`hold`]), so that a call into an
/// application made while it is held fails the check in debug builds. A
/// poisoned lock is taken as it is: every value one guards stays valid
/// whatever panicked while holding it.
#[derive(Debug, Default)]
pub struct CheckedLock<T>(std::sync::Mutex<T>);

/// A [`CheckedLock`] lock, held until dropped.
pub struct CheckedLockGuard<'a, T> {
    guard: std::sync::MutexGuard<'a, T>,
    _held: Held,
}

impl<T> CheckedLock<T> {
    /// `value`, behind the lock.
    pub const fn new(value: T) -> Self {
        Self(std::sync::Mutex::new(value))
    }

    /// Takes the lock, recording in debug builds that the thread holds it,
    /// taken where this was called.
    #[track_caller]
    pub fn lock(&self) -> CheckedLockGuard<'_, T> {
        let guard = self
            .0
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        CheckedLockGuard {
            guard,
            _held: hold(Location::caller()),
        }
    }
}

impl<T> std::ops::Deref for CheckedLockGuard<'_, T> {
    type Target = T;

    fn deref(&self) -> &T {
        &self.guard
    }
}

impl<T> std::ops::DerefMut for CheckedLockGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut T {
        &mut self.guard
    }
}

#[cfg(all(test, debug_assertions))]
mod tests {
    use super::{CheckedLock, LockHeldAcrossCall, check};

    /// A call into an application made while a `CheckedLock` lock is held fails
    /// the check, and one made after it is released passes.
    #[test]
    fn a_call_under_a_checked_lock_fails_the_check() {
        let lock = CheckedLock::new(0);
        let held = lock.lock();
        let failed = std::panic::catch_unwind(|| check("a test call"));
        let payload = failed.expect_err("the check fails");
        assert!(payload.is::<LockHeldAcrossCall>());
        drop(held);
        check("a test call");
    }
}
