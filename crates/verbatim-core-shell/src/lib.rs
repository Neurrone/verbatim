//! Core's shell in the rewrite (`docs/design/protocol.md`, change 1): the
//! loop of Core's thread, which steps Core's reducer and applies its effects
//! in order, the resource table of the children it launches, the launch
//! threads, and the shell I/O thread that reads every child's pipe
//! (`books/dev/src/reference/crates/verbatim-core-shell.md`). Its code is
//! safe: every unsafe call is in the wrapper crates it calls, but for the
//! executable's start.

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
#![forbid(unsafe_code)]

pub mod control;
pub mod core_exit;
pub mod first;
pub mod harness;
pub mod keys;
pub mod latency;
pub mod launch;
pub mod locale;
pub mod log;
pub mod menu;
pub mod shell;
pub mod speech;
pub mod table;
pub mod windows;

pub use verbatim_core_shell_logic::serve::{
    Lost, Shell, Steps, Taken, ThreadName, Waits, serve, serve_to_end, steps,
};

/// Why Core's loop stopped, in the live shell, whose exit ends the process
/// and so never ends the loop.
pub type Ended = verbatim_core_shell_logic::serve::Ended<std::convert::Infallible>;

#[cfg(test)]
mod tests;
