//! UIA client stack (decision D1).
//!
//! Event registrations attach cache requests so events arrive with name,
//! role, states, and patterns prefetched in one round trip; callbacks arrive
//! on dedicated multithreaded-apartment threads separate from the threads that
//! make UIA calls. Everything here runs inside an outpost process and maps
//! into the normalized model ([`verbatim_model`]).
//!
//! The pieces:
//!
//! - [`Uia`] — a per-thread client wrapper; each outpost thread that talks to
//!   UIA owns one, for focus and query lookups and the cache requests the
//!   shapes declare.
//! - [`Registration`] â€” a property-change, automation-event, or notification
//!   subscription over a [`Scope`] (given windows, the whole desktop, or
//!   given elements) that can be moved without waiting, as two event
//!   handler groups built once ([`Group`], [`Part`]): the listener's
//!   desktop-wide subscriptions, with the global focus handler on the same
//!   client ([`Subscription::Focus`]), and an outpost's focus-following
//!   subscription.
//! - [`raw_probe`] — the arbitration probe, one window message rather
//!   than a UIA connection, its outcome read by [`raw_probe_verdict`]; the
//!   readers send it raw ([`raw_probe_parts`]) for the reader rules to
//!   judge (blocking; run it only on a deadline-guarded worker).
//! - [`map`] â€” control-type, role, and state mapping into the model.
//! - The shape module ([`Shape`], [`Cached`], [`Request`], [`Live`]) â€” every
//!   cached read of an element, declared together with the cache request
//!   that fills it (`books/dev/src/explanation/design/uia-shapes.md`): the only cached reads in
//!   the workspace.
//! - [`calls`] â€” what this crate counts as a cross-process call, in the
//!   per-thread count `verbatim_win32::calls` keeps, and its count of
//!   failed cached reads.
//! - [`ElementExt`] and [`WalkerExt`] â€” safe wrappers over an element's
//!   live reads and the tree walker's steps, each holding one documented
//!   `unsafe` call and counting its cross-process call, so the code that
//!   reads UIA, here and in the outpost, is safe Rust.
//! - [`InMta`] â€” a COM object carried between the threads of the
//!   multithreaded apartment, which only a thread in it opens, with its
//!   proof `verbatim_win32::threads::Mta`.
//! - [`text`] â€” the same kind of wrappers over the text pattern and its
//!   ranges (milestone M4), which the outpost's text protocol reads with.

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

mod answered;
pub use answered::served_only_by_uia_proxies;
mod by_id;
pub use by_id::ByIdExt;
mod cache;
pub mod calls;
mod client;
mod com;
mod element;
mod focus;
mod group;
pub mod map;
mod mta;
mod probe;
mod proxy;
mod registry;
mod shape;
mod subscribe;
pub mod text;

pub use client::UIA_TRANSACTION_TIMEOUT;
pub use client::{UIA_CONNECTION_TIMEOUT, Uia, release_mta_usage};
pub use com::{
    Variant, init_mta, is_mixed, is_not_supported, leave_mta, raw_variant, runtime_id,
    variant_element, variant_f64, variant_i32, variant_i32_array, variant_optional_bool,
    variant_string,
};
pub use element::{
    ElementExt, WalkerExt, containing_grid, elements_of, elements_read, runtime_id_key, table_id,
};
pub use focus::FocusCallback;
pub use group::{FocusHandle, HandlerGroup};
pub use mta::{Apartment, InMta};
pub use probe::{
    RawProbe, UIA_RAW_PROBE_TIMEOUT_MS, raw_probe, raw_probe_parts, raw_probe_verdict,
};
pub use registry::Interning;
pub use shape::{
    Absent, Agile, Ancestor, AncestorGates, ById, Cached, CachedRead, Cell, ComboBoxRefresh,
    Covers, Description, DialogText, Direction, ElementValue, Fill, FocusInput, GridCounts,
    IdRequest, Kept, LEFT_OUT_WHEN_UNSUPPORTED, ListenerEvent, ListenerProgress, ListenerSelection,
    Live, Node, NodeGates, Place, Position, PropertyEvent, RecordedEvent, Request, RoleCore,
    SelectedItem, SelectionContainer, Shape, ShellButton, Shortcut, States, SuggestionsRefresh,
    TextAreaPattern, TextEvent, Ungated, ValueSet, WindowLookup,
};
#[cfg(feature = "faults")]
pub use subscribe::kept_for_tests;
pub use subscribe::{
    ActiveTextPositionCallback, ElementCallback, EventCallback, Group, Keyed, LISTENER_EVENTS,
    NotificationCallback, Part, PropertyCallback, PropertyValueCallback, Registration, Reply,
    Scope, StructureCallback, Subscription, Work, followed_properties, registering_thread_runs,
    start_registering_thread,
};
