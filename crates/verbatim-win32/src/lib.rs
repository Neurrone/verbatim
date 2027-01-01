//! Safe forms of single Windows calls that more than one of Verbatim's crates
//! makes: local queries of windows and processes, what a thread waits on, and a
//! process's own clock, priorities and end. None of them but [`clipboard`]'s waits
//! on an application, so each other is safe on any thread, a hung application's
//! windows included.
//!
//! - [`window`]: window queries by handle.
//! - [`provider`]: the process that serves a window's UI Automation, which
//!   for a console window is its console host, not the client Windows names
//!   as its owner.
//! - [`integrity`]: a process's integrity level, and the label Verbatim's
//!   processes take at their own.
//! - [`keyboard`]: whether a key is down, and keyboard inputs sent, for
//!   Core's strokes and the keys a client asks for.
//! - [`process`]: whether a process runs, when it was created and its
//!   executable.
//! - [`held_locks`]: the debug-build check that no call into an
//!   application is made under a `CheckedLock`.
//! - [`calls`]: each thread's count of the calls the backends make, and the
//!   mark of a thread that releases no COM object.
//! - [`busy_stamp`]: whether a thread is in a turn, and since when, as it tells it.
//! - [`clock`]: the one clock of a run's processes.
//! - [`command_line`]: an argument quoted for a command line.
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
//! - [`alarm`], [`event`] and [`signal`]: what a thread waits on, a signal being an
//!   event handed to a process this one starts.
//! - [`catching`]: the one catch of a panic at an edge, and the marks of its
//!   thread.
//! - [`ending`]: how a process ends itself without DLLs' detach code.
//! - [`error_reporting`]: whether Windows Error Reporting handles a process's
//!   crashes.
//! - [`inheriting`]: whether a started process inherits a handle, and the take of
//!   one this process inherited.
//! - [`run`]: what Windows says of a process by its id.
//! - [`scheduling`]: a thread's priority.
//! - [`session`]: the calling process's session, window station and desktop, which
//!   Verbatim and the test agent check before starting.
//! - [`values`]: Windows' handles, counts, times and errors as Rust's.
//! - [`wake`]: a wait for another thread's wake that answers the waiting
//!   thread's messages.
//!
//! Tier: Windows-specific. Its one thread is the keyboard hook's, which `catching::KeyHookThread::spawn` starts to mark it. Every query but the clipboard's is local and waits on no application, so it is safe on any thread, a hung application's windows included, and none is counted as a call. A query that may find no window, thread or process answers `None`; a `ThreadId` and a `Pid` are never 0.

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

pub mod alarm;
pub mod busy_stamp;
pub mod calls;
pub mod cancel;
pub mod catching;
pub mod clipboard;
pub mod clock;
pub mod command_line;
pub mod duplication;
pub mod ending;
pub mod error_reporting;
pub mod event;
pub mod held_locks;
pub mod inheriting;
pub mod integrity;
pub mod keyboard;
pub mod machine;
pub mod process;
pub mod provider;
pub mod rename;
pub mod run;
pub mod scheduling;
pub mod section;
pub mod session;
pub mod short_lived;
pub mod signal;
pub mod system;
#[cfg(feature = "test-support")]
pub mod testing;
pub mod threads;
pub mod token;
pub mod values;
pub mod version;
pub mod wake;
pub mod window;
pub mod window_facts;
