//! The MSAA client calls of the rewrite's Windows `Platform`
//! (`verbatim-live`) and of the event recorder: the safe `IAccessible`
//! wrappers ([`Accessible`]), the `WinEvent` hooks that deliver each event
//! to its own sink ([`sink_hook`]), the window messages with integer
//! parameters ([`send_integers`]) and an edit control's three typed sends
//! ([`edit_selection`], [`window_text`], [`edit_line`]).
//!
//! `unsafe` code lives only in the private modules that wrap the platform:
//! `accessible`, the safe MSAA wrappers (an `IAccessible` with its child id,
//! and the `oleacc` acquisition functions); `window`, the window messages;
//! and [`sink_hook`], the `WinEvent` hooks and their message loop.
//!
//! Tier: Windows-specific. The wrappers run on the thread that calls them; the `WinEvent` hook's thread and message loop are `sink_hook`'s. Start reading at `accessible.rs`.
//!
//! - Of `IAccessible2` it asks only whether an object has it (`Accessible::ia2`, a counted `QueryService`), and a result holds the interface as the `IUnknown` the service handed over, as NVDA's `QueryService` does, so no `IAccessible2` method is bound.

// Unit tests may panic, index, cast and compute freely
// (`docs/design/lints-and-unsafe.md`, section 1).
#![cfg_attr(
    test,
    allow(
        clippy::arithmetic_side_effects,
        clippy::as_conversions,
        clippy::exit,
        clippy::expect_used,
        clippy::indexing_slicing,
        clippy::panic,
        clippy::panic_in_result_fn,
        clippy::string_slice,
        clippy::unreachable,
        clippy::unwrap_in_result,
        clippy::unwrap_used
    )
)]
// A wrapper crate: it wraps a Windows or C interface behind a safe API, so
// its unsafe code is allowed here and denied in every crate that uses it
// (`docs/design/lints-and-unsafe.md`, section 5).
#![allow(unsafe_code)]

mod accessible;
mod com;
pub mod sink_hook;
mod window;

pub use accessible::{Accessible, Ia2, Reached, TextField, address_of};
pub use com::CHILDID_SELF;
pub use sink_hook::{EVENT_THREAD_PRIORITY, event_clock};
pub use window::{IntegerMessage, edit_line, edit_selection, send_integers, window_text};
