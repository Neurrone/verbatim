//! What both of Verbatim's readers, an outpost and the focus listener,
//! apply before reading: NVDA's class verdict and the class name
//! normalization it is judged on ([`class`]), the rule a dialog's own text
//! is gathered by, over each backend's objects ([`dialog`]), a window's
//! handle that is never 0 ([`Window`]), the console window's class, the numbering of
//! what a reader writes to Core ([`Numbered`]), and the text protocol's
//! algorithms over a backend's text, which both executors run ([`text`]). A
//! rule both apply is defined here once, since the two readers' crates may
//! not depend on each other and no test could tie two copies (decision
//! D14, "Where the rules run"). Pure: no Windows dependency, no call and
//! no clock.

#![allow(
    clippy::map_unwrap_or,
    reason = "the rewrite deletes this crate, so a lint newer than its code is not applied to it"
)]
#![forbid(unsafe_code)]
// Non-test code never panics, overflows or truncates silently: arithmetic
// is checked or saturating, indexing goes through `get`, and casts through
// `From` or `TryFrom`. Tests are exempt, since a panic is how a test fails.
#![deny(
    clippy::arithmetic_side_effects,
    clippy::as_conversions,
    clippy::exit,
    clippy::expect_used,
    clippy::indexing_slicing,
    clippy::panic,
    clippy::panic_in_result_fn,
    clippy::string_slice,
    clippy::todo,
    clippy::unimplemented,
    clippy::unreachable,
    clippy::unwrap_in_result,
    clippy::unwrap_used
)]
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
        clippy::todo,
        clippy::unimplemented,
        clippy::unreachable,
        clippy::unwrap_in_result,
        clippy::unwrap_used
    )
)]

pub mod class;
pub mod dialog;
pub mod numbered;
pub mod text;
mod window;

pub use numbered::Numbered;
pub use window::Window;

/// The console host's window class. A console window's provider is the
/// console host, the process of the window's thread, while
/// `GetWindowThreadProcessId` names the console's client as its owner.
pub const CONSOLE_WINDOW_CLASS: &str = "ConsoleWindowClass";
