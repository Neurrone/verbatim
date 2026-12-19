//! The Windows calls of the guardian and of Core's side of its link
//! (`books/dev/src/reference/adr/0010-the-guardian.md`), wrapped behind safe types so that neither
//! the guardian's crate nor Core's shell holds unsafe code.
//!
//! - [`page`]: the Core page, its busy stamp and crash record, the events
//!   of each Core's run, and the command line that hands them to Core.
//! - [`job`]: the generation job, Core's start inside it, and the process
//!   handles the guardian holds.
//! - [`pipe`]: the instance pipe, the guardian's server end and a launch's
//!   client end.
//! - [`window`]: the guardian's hidden window and its one wait, the screen
//!   reader flag, the error mode and the clock the guardian judges by.
//! - [`snapshot`]: a snapshot of Core's process and the minidump written
//!   from it.

pub mod job;
pub mod page;
pub mod pipe;
pub mod snapshot;
pub mod window;

use std::os::windows::io::{AsRawHandle, OwnedHandle};

use windows::Win32::Foundation::HANDLE;

/// A handle's raw value for a Windows call.
fn raw(handle: &OwnedHandle) -> HANDLE {
    HANDLE(handle.as_raw_handle())
}
