//! The replay's catch of a panic in the code it runs, at each edge where
//! the live process catches one (containment's design, section 1.3): a
//! worker's job, a registration thread's item, a callback's event and the
//! main thread's turn.
//!
//! The replay depends on no Windows-tier crate, so it catches with
//! `std::panic::catch_unwind` rather than `verbatim_process::panics`'
//! `catching`, whose mark only Verbatim's own panic hook reads. It learns a
//! panic's location from a hook it sets once, which writes the location in
//! the form the live hook records it and then runs the hook set before it,
//! so a panic is still reported as before (Claude, 2026-12-20).

use std::any::Any;
use std::cell::RefCell;
use std::panic::{AssertUnwindSafe, PanicHookInfo};
use std::sync::Once;

/// A panic the replay caught.
pub struct Caught {
    /// Its payload, resumed when the recording holds no such panic.
    payload: Box<dyn Any + Send>,
    /// Where it panicked, as the live hook writes it.
    pub location: Option<String>,
}

impl Caught {
    /// Its message, when its payload is text.
    #[must_use]
    pub fn message(&self) -> Option<&str> {
        self.payload
            .downcast_ref::<&str>()
            .copied()
            .or_else(|| self.payload.downcast_ref::<String>().map(String::as_str))
    }

    /// Unwinds on with it: the recording holds no panic there, so it is the
    /// replay's own failure, or one the live run did not have.
    pub fn resume(self) -> ! {
        std::panic::resume_unwind(self.payload)
    }
}

impl std::fmt::Debug for Caught {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Caught")
            .field("message", &self.message())
            .field("location", &self.location)
            .finish_non_exhaustive()
    }
}

thread_local! {
    /// Where this thread's last panic was, written by the hook.
    static LOCATION: RefCell<Option<String>> = const { RefCell::new(None) };
}

/// Sets the hook once.
static HOOKED: Once = Once::new();

/// Writes where `info`'s panic is, as `verbatim_process::panics`' hook
/// writes it in the recording's `panic` line.
fn located(info: &PanicHookInfo<'_>) {
    let location = info.location().map(|location| {
        format!(
            "{}:{}:{}",
            location.file(),
            location.line(),
            location.column()
        )
    });
    let _ = LOCATION.try_with(|last| *last.borrow_mut() = location);
}

/// Runs `body`, catching a panic in it. The replay trusts nothing `body`
/// borrowed after a panic but what the live process trusts after its
/// catch, so `body` is not asked to be unwind-safe.
///
/// # Errors
///
/// `body` panicked.
pub fn catching<T>(body: impl FnOnce() -> T) -> Result<T, Caught> {
    HOOKED.call_once(|| {
        let before = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            located(info);
            before(info);
        }));
    });
    let _ = LOCATION.try_with(|last| last.borrow_mut().take());
    std::panic::catch_unwind(AssertUnwindSafe(body)).map_err(|payload| Caught {
        payload,
        location: LOCATION
            .try_with(|last| last.borrow_mut().take())
            .ok()
            .flatten(),
    })
}
