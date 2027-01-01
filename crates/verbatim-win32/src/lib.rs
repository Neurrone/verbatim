//! The local window and process queries more than one of Verbatim's roles
//! makes: an outpost, the focus listener, the MSAA and UIA clients, and
//! Core's shell. None of them but [`clipboard`]'s waits on an application, so each
//! other is safe on any thread, a hung application's windows included.
//!
//! - [`window`]: window queries by handle.
//! - [`provider`]: the process that serves a window's UI Automation, which
//!   for a console window is its console host, not the client Windows names
//!   as its owner.
//! - [`integrity`]: a process's integrity level, and the label Verbatim's
//!   processes take at their own.
//! - [`keyboard`]: whether a key is down, and keyboard inputs sent, for
//!   Core's stroke sender.
//! - [`process`]: whether a process runs, when it was created and its
//!   executable.
//! - [`held_locks`]: the debug-build check that no call into an
//!   application is made under a `CheckedLock`.
//! - [`calls`]: each thread's count of the calls the backends make, and the
//!   mark of a thread that releases no COM object.
//! - [`clock`]: the one clock of a run's processes.
//! - [`system`]: the reads of windows and processes, and the clock, as the recorded API
//!   names them.
//! - [`clipboard`]: the clipboard's text, whose read can wait on a program.
//! - [`duplication`]: Desktop Duplication of the screen, for a video.
//! - [`machine`]: the Windows a recording is made on.
//! - [`rename`]: a rename that replaces nothing.
//! - [`section`]: a section a parent shares with its child: the Core
//!   page and each process's ring.
//! - [`token`]: a recording's token of a finalizer.
//! - [`version`]: the version of a process's program, and of a file.
//! - [`threads`]: proofs of what a thread is: that work that may block is
//!   allowed on it, or which of COM's apartments it is in.
//! - [`cancel`]: a thread's outgoing COM call cancelled from another, and
//!   a bounded wait for a thread's end.
//! - [`wake`]: a wait for another thread's wake that answers the waiting
//!   thread's messages.
//!
//! Tier: Windows-specific, with no thread of its own. Every query but the clipboard's is local and waits on no application, so it is safe on any thread, a hung application's windows included, and none is counted as a call. A query that may find no window, thread or process answers `None`; a `ThreadId` and a `Pid` are never 0.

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

pub mod calls;
pub mod cancel;
pub mod clipboard;
pub mod clock;
pub mod duplication;
pub mod held_locks;
pub mod integrity;
pub mod keyboard;
pub mod machine;
pub mod process;
pub mod provider;
pub mod rename;
pub mod section;
pub mod system;
pub mod threads;
pub mod token;
pub mod version;
pub mod wake;
pub mod window;
pub mod window_facts;
