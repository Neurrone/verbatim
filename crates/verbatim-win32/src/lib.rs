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

pub mod calls;
pub mod held_locks;
pub mod integrity;
pub mod process;
pub mod provider;
pub mod window;
pub mod window_facts;
