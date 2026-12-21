//! The replay's catch of a panic in the code it runs where the recording
//! holds the live thread's contained panic (`reader`'s docs), so that the
//! replay's own panic, if it has one, is held against the recorded one.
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

use verbatim_recording::line::Kind;

use crate::judge::Lack;
use crate::recording::TurnEnd;
use crate::world::World;

/// A panic the replay caught.
pub struct Caught {
    /// Its payload.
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
}

impl Caught {
    /// Unwinds on with its payload, past the catch that caught it.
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

/// Judges `caught`, a panic of the replay's own in `world`'s current turn: held
/// against the turn's `panic` line, by message and file, since a line and a
/// column differ with every edit above them; and lacking where it holds none.
pub fn judged(world: &World, caught: &Caught) {
    let TurnEnd::Panicked { at } = world.turn_end() else {
        return world.lacks(Lack::Panic(
            caught.message().map(str::to_owned),
            caught.location.clone(),
        ));
    };
    let Some(Kind::Panic(recorded)) = world.process().lines.get(at).map(|line| &line.kind) else {
        return;
    };
    let file = |location: &str| {
        let file = location.rsplitn(3, ':').nth(2);
        file.unwrap_or(location).to_owned()
    };
    let replayed = (caught.message(), caught.location.as_deref().map(file));
    let live = (
        Some(recorded.message.as_str()),
        Some(file(&recorded.location)),
    );
    if replayed != live {
        world.differs(format_args!(
            "a contained panic differs: replayed {replayed:?}, recorded {live:?}"
        ));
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
