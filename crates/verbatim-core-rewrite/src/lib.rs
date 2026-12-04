//! The rewrite's Core (`docs/design/rewrite/design.md`, "Core's queue and
//! its async rules"): one queue of jobs, run one at a time, and the records
//! they write. It replaces `verbatim-core`.
//!
//! A job is an async function. It waits only through [`Cx::ask`],
//! [`Cx::run_pending`] and [`Cx::blocking`], and anything may happen
//! meanwhile. Its other calls act at once, in the order they are written.
//!
//! ```
//! use verbatim_core_rewrite::{Core, Cx, Ended};
//!
//! async fn job(mut cx: Cx) -> Ended {
//!     let now = cx.read(Core::now);
//!     cx.run_pending().await;
//!     cx.say(format!("{now:?}"));
//!     Ended::Done
//! }
//! ```
//!
//! A change may take what is `Send`, and a read is given the name of its fact:
//!
//! ```
//! use verbatim_core_rewrite::Cx;
//!
//! fn job(cx: &mut Cx, other: u64) {
//!     cx.change(move |_core| drop(other));
//!     cx.read(|_core| 1);
//!     cx.read_for(|_core, other| *other, other);
//! }
//! let _ = job as fn(&mut Cx, u64);
//! ```
//!
//! A change that takes a context does not compile, since Core's records are
//! borrowed meanwhile:
//!
//! ```compile_fail
//! use verbatim_core_rewrite::Cx;
//!
//! fn job(cx: &mut Cx, other: Cx) {
//!     cx.change(move |_core| drop(other));
//! }
//! let _ = job as fn(&mut Cx, Cx);
//! ```
//!
//! Nor does a read that captures anything:
//!
//! ```compile_fail
//! use verbatim_core_rewrite::Cx;
//!
//! fn job(cx: &mut Cx, other: u64) {
//!     cx.read(move |_core| other);
//! }
//! let _ = job as fn(&mut Cx, u64);
//! ```
//!
//! Nor one given a context:
//!
//! ```compile_fail
//! use verbatim_core_rewrite::Cx;
//!
//! fn job(cx: &mut Cx, other: Cx) {
//!     cx.read_for(|_core, _other| 1, other);
//! }
//! let _ = job as fn(&mut Cx, Cx);
//! ```
//!
//! Nor does a fact handed out of Core's records:
//!
//! ```compile_fail
//! use verbatim_core_rewrite::{Cx, NotSend};
//!
//! fn job(cx: &Cx) {
//!     cx.read(|_core| NotSend::default());
//! }
//! ```
//!
//! Nor does a job that joins two waits:
//!
//! ```compile_fail
//! use verbatim_core_rewrite::Cx;
//!
//! async fn job(mut cx: Cx) {
//!     let first = cx.run_pending();
//!     let second = cx.run_pending();
//!     first.await;
//!     second.await;
//! }
//! ```
//!
//! Nor a job that waits for a follow, which a record alone may ask:
//!
//! ```compile_fail
//! use verbatim_core_rewrite::{Cx, Peer};
//! use verbatim_model::peer::{batch::Filters, step::Follow};
//!
//! async fn job(mut cx: Cx) {
//!     let filters = Filters { kinds: Vec::new(), ignored: Vec::new(), known: Vec::new() };
//!     let _ = cx.ask(Peer::Listener, Follow::desktop(filters)).await;
//! }
//! ```
//!
//! The same wait for a change of its filters compiles, so it is the follow
//! the compiler refuses above:
//!
//! ```
//! use verbatim_core_rewrite::{Cx, Peer};
//! use verbatim_model::peer::{batch::Filters, step::ChangeFilters};
//!
//! async fn job(mut cx: Cx) {
//!     let filters = Filters { kinds: Vec::new(), ignored: Vec::new(), known: Vec::new() };
//!     let _ = cx.ask(Peer::Listener, ChangeFilters::new(filters)).await;
//! }
//! ```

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

mod core;
pub mod features;
mod machinery;
#[cfg(test)]
mod tests;

pub use core::{Core, NotSend};
pub use features::probe;
pub use machinery::cx::{Cx, Readable};
pub use machinery::driver::{Decision, Defect, Driver, Dump, Effect, InUse, Input};
pub use machinery::keys::{KeyLine, KeyState, Press};
pub use machinery::links::{Peer, Serving};
pub use machinery::queue::{Ended, Entry, WaitPoint};
pub use machinery::speech::{Speech, SpeechItem};
pub use machinery::tickets::{Call, Due, Wake};
pub use machinery::work::{Blocking, Clipboard, Shell, ShellWork, WorkDone, WorkFailed};
