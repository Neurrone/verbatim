//! The MSAA client calls of the rewrite's Windows `Platform`
//! (`verbatim-live`) and of the event recorder: the safe `IAccessible`
//! wrappers ([`Accessible`]), the `WinEvent` hooks that deliver each event
//! to its own sink ([`sink_hook`]), the window messages with integer
//! parameters ([`send_integers`]) and an edit control's three typed sends
//! ([`edit_selection`], [`window_text`], [`edit_line`]), and Uniscribe's characters
//! over a line ([`uniscribe`]).
//!
//! `unsafe` code lives only in the private modules that wrap the platform:
//! `accessible`, the safe MSAA wrappers (an `IAccessible` with its child id,
//! and the `oleacc` acquisition functions); `window`, the window messages;
//! [`uniscribe`], Uniscribe's character breaks; and [`sink_hook`], the `WinEvent`
//! hooks and their message loop.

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
pub mod uniscribe;
mod window;

pub use accessible::{Accessible, Ia2, Reached, TextField, address_of};
pub use com::CHILDID_SELF;
pub use sink_hook::{EVENT_THREAD_PRIORITY, event_clock};
pub use window::{IntegerMessage, edit_line, edit_selection, send_integers, window_text};
