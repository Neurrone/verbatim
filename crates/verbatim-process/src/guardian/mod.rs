//! The Windows calls of the guardian and of Core's side of its link
//! (ADR 0010, "The guardian"), wrapped behind safe types so that neither
//! the guardian's crate nor Core's shell holds unsafe code.
//!
//! - [`page`]: the Core page and its busy stamp, the events of each Core's
//!   run, its crash link ([`crate::crash`]), and the command line that hands them to Core.
//! - [`job`]: the generation job, Core's start inside it, and the process
//!   handles the guardian holds.
//! - [`pipe`]: the instance pipe, the guardian's server end and a launch's
//!   client end.
//! - [`requests`]: the private pipe Core asks for a recording on.
//! - [`window`]: the guardian's hidden window and its one wait, the screen
//!   reader flag and the clock the guardian judges by.

pub mod job;
pub mod page;
pub mod pipe;
pub mod requests;
pub mod window;

use verbatim_win32::values::raw;
