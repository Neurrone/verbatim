//! UIA client stack (decision D1).
//!
//! Event registrations attach cache requests so events arrive with name,
//! role, states, and patterns prefetched in one round trip; callbacks arrive
//! on dedicated multithreaded-apartment threads separate from the threads that
//! make UIA calls. Everything here runs inside an outpost process.
//!
//! The pieces:
//!
//! - [`Uia`] — a per-thread client wrapper; each outpost thread that talks to
//!   UIA owns one, for lookups and cache requests.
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
//! - [`ById`], filled by an [`IdRequest`]: every cached read of an element,
//!   by the ids its request held: the only cached reads in the workspace. A
//!   read's [`Held`] says when the element lacks the property, and a remote
//!   program's result ([`Answered`]) is read no other way.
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
//!
//! Tier: Windows-specific. It runs inside the outposts and the focus listener. Each thread that talks to UIA owns one `Uia` client of the multithreaded apartment, and event callbacks arrive on dedicated multithreaded-apartment threads apart from the threads that make calls. Start reading at `lib.rs`'s module list, then `by_id.rs` and `Registration`.
//!
//! - The two UIA timeouts are settings of the process, not of a client, so UIA's first-time setup sets them once, and every client and the provider probe wait for it; each bounds one request into a provider, and an operation of many requests is bounded by the deadline of the program it runs in (`verbatim_model::limits`).
//! - The coclass is `CUIAutomation8`, as NVDA creates, and every client turns on event coalescing and connection recovery and tells UIA's proxies never to raise the events Verbatim subscribes to from an application's `WinEvent`s, as NVDA's `ignoreWinEventsMap` does.
//! - `raw_probe` sends the one `WM_GETOBJECT` message and makes no UIA connection, so it answers correctly where a connection would meet another process's queued remote operation; it blocks, so it is called only from deadline-guarded threads.
//! - Every call that reaches the application is counted where it is made, in `verbatim_win32::calls`' per-thread count; the calls that connect to a window by its handle also count as connections, which the focus listener keeps at zero.
//! - A cached read of an id its request did not hold is refused with no read made ([`CachedRead::NotRequested`]), because UI Automation raises and reports an error for one, which cost a quarter of a processor in a terminal flood.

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

mod answered;
pub use answered::served_only_by_uia_proxies;
mod by_id;
pub use by_id::{Answered, ById, ByIdExt, CachedRead, Held, IdRequest};
mod cache;
pub mod calls;
mod client;
mod com;
mod defaults;
pub use defaults::{LackTold, lack_told, told_by_program};
mod element;
mod focus;
mod group;
mod mta;
mod probe;
mod proxy;
mod subscribe;
pub mod text;

pub use client::UIA_TRANSACTION_TIMEOUT;
pub use client::{UIA_CONNECTION_TIMEOUT, Uia, release_mta_usage};
pub use com::{
    Variant, init_mta, is_mixed, is_not_supported, leave_mta, not_supported, raw_variant,
    runtime_id, variant_element, variant_f64, variant_i32, variant_i32_array,
    variant_optional_bool, variant_string,
};
pub use element::{ElementExt, WalkerExt, children_in_range, elements_of, elements_read};
pub use focus::FocusCallback;
pub use group::{FocusHandle, HandlerGroup};
pub use mta::{Apartment, InMta};
pub use probe::{
    RawProbe, UIA_RAW_PROBE_TIMEOUT_MS, raw_probe, raw_probe_parts, raw_probe_verdict,
};
pub use subscribe::{
    ActiveTextPositionCallback, ElementCallback, EventCallback, Group, Keyed, NotificationCallback,
    Part, PropertyCallback, PropertyValueCallback, Registration, Reply, Scope, StructureCallback,
    Subscription, Work, followed_properties, start_registering_thread,
};
