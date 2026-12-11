//! MSAA/IA2 client stack (decision D1).
//!
//! `WinEvent`s arrive via out-of-context hooks, the focus listener's
//! desktop-wide and the console host's outpost's scoped to its process;
//! from the `IAccessible` an event names, the outpost's worker reads
//! name/role/value/state and maps into the normalized model. Every property is
//! a cross-process COM round trip, so all acquisition runs on the outpost's
//! deadline-guarded worker (risk R1). The `IAccessible2` interfaces (text,
//! hypertext, relations) are not implemented yet; roadmap M7 adds them in
//! [`acquire`].
//!
//! The pieces:
//!
//! - [`WinEventHook`] — the out-of-context hooks, installed on an event thread
//!   and delivered through its message loop, for a caller-chosen set of event
//!   kinds ([`LISTENER_SUBSCRIPTIONS`] globally for the focus listener, or
//!   [`CONSOLE_SUBSCRIPTIONS`] for the console host's outpost).
//! - [`acquire`] — acquisition and mapping on the worker, including the
//!   focus-now read.
//! - [`NodeIdRegistry`] — [`NodeId`](verbatim_model::NodeId)s for MSAA
//!   objects, with the object kept behind each, sharing a mint counter with
//!   UIA.
//! - [`map`] — role and state mapping into the model.
//! - [`class`] — a window's class name normalized as NVDA normalizes it
//!   (`verbatim_reader_rules::class`), which every class-based rule
//!   compares.
//! - [`event_thread`] — the thread that installs the `WinEvent` hooks and
//!   runs the message loop they are delivered through, which an outpost
//!   and the focus listener each run.
//! - [`calls`] — what [`acquire`] and the rest count as a cross-process
//!   call, in the per-thread count `verbatim_win32::calls` keeps, which
//!   the outpost's worker takes around each entry it handles.
//! - [`dialog`] — the objects a dialog's own text is gathered from, read
//!   as the gathering asks for each property.
//! - [`edit`] — the standard Win32 edit and rich edit controls' text,
//!   through their window messages (milestone M4), as NVDA's
//!   `EditTextInfo` reads them.
//! - [`text`] — an edit control's text as a text source, and the MSAA
//!   executor's text arms over it.
//! - [`uniscribe`] — characters and words as Uniscribe breaks them, which
//!   NVDA's `EditTextInfo` uses for an edit control's characters and a
//!   plain edit control's words.
//!
//! `unsafe` code lives only in the private modules that wrap the platform:
//! `accessible`, the safe MSAA wrappers (an `IAccessible` with its child id,
//! and the `oleacc` acquisition functions) that [`acquire`] is written
//! against; `window`, the window functions and the list view and tree view
//! messages; `hook`, the `WinEvent` hooks; [`event_thread`], its message
//! loop; [`edit`], the edit
//! controls' messages and the target memory some of them need; and
//! [`uniscribe`], its calls into Uniscribe and the C runtime.
//! [`acquire`] itself is safe code.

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
pub mod acquire;
pub mod batch;
pub mod calls;
pub mod class;
mod com;
pub mod dialog;
pub mod edit;
pub mod equality;
pub mod event_thread;
mod hook;
pub mod list_view;
pub mod map;
mod registry;
pub mod sink_hook;
pub mod text;
pub mod uniscribe;
mod window;

pub use accessible::{Accessible, Reached, TextField, address_of, is_gone};
pub use com::CHILDID_SELF;
pub use hook::{
    CONSOLE_SUBSCRIPTIONS, LISTENER_SUBSCRIPTIONS, WinEvent, WinEventCallback, WinEventHook,
    WinEventKind, event_clock, is_shell_foreground_class, suspend_kinds, tell_kind,
};
#[cfg(feature = "sync-marker")]
pub use hook::{SyncMarker, SyncMarkerCallback};
pub use registry::{
    Facts, Found, Held, Interning, Kept, KeptObject, MsaaKey, NodeIdRegistry, Released,
};
pub use window::{IntegerMessage, Unanswered, send_integers};
