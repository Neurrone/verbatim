//! The rewrite's readers on Windows: the calls the listener and the
//! outposts make, as the Windows `Platform`, and the threads that make them
//! (`books/dev/src/reference/crates/verbatim-reader-windows.md`). Its code
//! is safe: every unsafe call is in the wrapper crates it calls.

#![forbid(unsafe_code)]

pub mod events;
pub mod platform;
pub mod programs;
pub mod shell;
pub mod waiter;
pub mod worker;
