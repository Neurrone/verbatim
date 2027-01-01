//! How a program Verbatim starts and the one that starts it reach each other: the
//! line it is started with, the handles it inherits, and what those handles are.
//!
//! - [`arguments`]: the readers' lines.
//! - [`start`]: a process's own line, parsed once, and its recorder, started once
//!   as that line says.
//! - [`inherited`]: a child's pipes and crash link, taken once from its line.
//! - [`page`]: the Core page and its busy stamp, the events of each Core's run and
//!   the argument that hands them to Core.
//! - [`requests`]: the private pipe Core asks its guardian for a recording on.
//! - [`recorder`]: the guardian's link to the recording process.
//! - [`start_fault`]: the fault a test hands a program in its environment.
//! - [`run`]: this process's own run, as the protocol names it.

pub mod arguments;
pub mod inherited;
pub mod page;
pub mod recorder;
pub mod requests;
pub mod run;
pub mod start;
pub mod start_fault;

#[cfg(test)]
mod crash_link_tests;
