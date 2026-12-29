//! The MSAA client calls of the rewrite's Windows `Platform`
//! (`verbatim-live`) and of the event recorder: the safe `IAccessible`
//! wrappers ([`Accessible`]), the `WinEvent` hooks that deliver each event
//! to its own sink ([`sink_hook`]), the window messages with integer
//! parameters ([`send_integers`]) and an edit control's three typed sends
//! ([`edit_selection`], [`window_text`], [`edit_line`]).
//!
//! `unsafe` code lives only in the private modules that wrap the platform:
//! `accessible`, the safe MSAA wrappers (an `IAccessible` with its child id,
//! and the `oleacc` acquisition functions); `ia2`, `IAccessible2`'s table of
//! methods and the five reads made through it; `window`, the window messages;
//! and [`sink_hook`], the `WinEvent` hooks and their message loop.
//!
//! Tier: Windows-specific. The wrappers run on the thread that calls them; the `WinEvent` hook's thread and message loop are `sink_hook`'s, whose procedure catches a sink's panic per event and drops the event. Start reading at `accessible.rs`.
//!
//! - An object's `IAccessible2` ([`Ia2`]) comes only from [`Accessible::ia2`], a counted `QueryService`, as NVDA's does. Its reads cross processes through `ia2comproxy.dll`, which Windows 11 registers; where no marshalling code is registered, `Accessible::ia2` fails and the object stays a plain MSAA one. `examples/read_ia2.rs` makes each read of a running browser's objects and times it.

// Unit tests may panic, index, cast and compute freely.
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
        clippy::unwrap_used,
        clippy::wildcard_enum_match_arm
    )
)]
// A wrapper crate: it wraps a Windows or C interface behind a safe API, so
// its unsafe code is allowed here and denied in every crate that uses it.
#![allow(unsafe_code)]

mod accessible;
mod com;
mod ia2;
mod numbers;
pub mod sink_hook;
mod window;

pub use accessible::{Accessible, Reached, TextField, address_of};
pub use com::CHILDID_SELF;
pub use ia2::{GroupPosition, Ia2};
pub use sink_hook::{EVENT_THREAD_PRIORITY, event_clock};
pub use window::{IntegerMessage, edit_line, edit_selection, send_integers, window_text};
