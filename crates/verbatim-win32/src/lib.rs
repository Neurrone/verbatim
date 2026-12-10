//! The local window and process queries more than one of Verbatim's roles
//! makes: an outpost, the focus listener, the MSAA and UIA clients, and
//! Core's supervisor. None of them waits on an application, so each is safe
//! on any thread, a hung application's windows included.
//!
//! - [`window`]: window queries by handle.
//! - [`provider`]: the process that serves a window's UI Automation, which
//!   for a console window is its console host, not the client Windows names
//!   as its owner.
//! - [`integrity`]: a process's integrity level.
//! - [`process`]: whether a process runs, when it was created and its
//!   executable.
//! - [`held_locks`]: the debug-build check that no call into an
//!   application is made under one of the outpost's locks.
//! - [`calls`]: the call gate an outpost's worker installs, which refuses
//!   every counted call once the worker is abandoned and tests a window
//!   message's window with the outpost's reader.
//! - [`duplication`]: Desktop Duplication of the screen, for a video.
//! - [`machine`]: the Windows a recording is made on.
//! - [`segment`]: a recording's memory-mapped segment files.
//! - [`timer`]: a high-resolution waitable timer.
//! - [`token`]: a recording's token of a finalizer.
//! - [`threads`]: proofs of what a thread is: that work that may block is
//!   allowed on it, or that it is in COM's multithreaded apartment.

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

pub mod calls;
pub mod duplication;
pub mod held_locks;
pub mod integrity;
pub mod machine;
pub mod process;
pub mod provider;
pub mod segment;
pub mod system_windows;
pub mod threads;
pub mod timer;
pub mod token;
pub mod window;
pub mod window_facts;
