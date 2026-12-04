//! The rewrite's Core (`docs/design/rewrite/design.md`, "Core's queue and
//! its async rules"): one queue of jobs, run one at a time, and the records
//! they write. It replaces `verbatim-core`.
//!
//! A job is an async function. It reads and writes Core's records only
//! through [`Cx::read`] and [`Cx::apply`], and waits only through
//! [`Cx::ask`], [`Cx::run_pending`] and [`Cx::blocking`].
//!
//! ```
//! use verbatim_core_rewrite::{Cx, Ended};
//!
//! async fn job(mut cx: Cx) -> Ended {
//!     let now = cx.apply(|core| core.now()).await;
//!     cx.run_pending(verbatim_core_rewrite::probe::Stage::Read).await;
//!     let _ = now;
//!     Ended::Done
//! }
//! fn queued(job: impl Future + Send) {}
//! fn check(cx: Cx) {
//!     queued(job(cx));
//! }
//! ```
//!
//! A fact of a record's held across a wait does not compile:
//!
//! ```compile_fail
//! use verbatim_core_rewrite::{Cx, Ended, NotSend};
//!
//! async fn job(mut cx: Cx) -> Ended {
//!     let fact = NotSend::default();
//!     cx.run_pending(verbatim_core_rewrite::probe::Stage::Read).await;
//!     let _ = fact;
//!     Ended::Done
//! }
//! fn queued(job: impl Future + Send) {}
//! fn check(cx: Cx) {
//!     queued(job(cx));
//! }
//! ```
//!
//! Nor does one handed out of Core's records:
//!
//! ```compile_fail
//! use verbatim_core_rewrite::{Cx, NotSend};
//!
//! async fn job(mut cx: Cx) {
//!     cx.read(|_core| NotSend::default()).await;
//! }
//! ```
//!
//! Nor does a job that joins two waits:
//!
//! ```compile_fail
//! use verbatim_core_rewrite::{Cx, probe::Stage};
//!
//! async fn job(mut cx: Cx) {
//!     let first = cx.run_pending(Stage::Read);
//!     let second = cx.run_pending(Stage::Read);
//!     first.await;
//!     second.await;
//! }
//! ```
//!
//! Nor a job that waits for a follow, which a record alone may ask:
//!
//! ```compile_fail
//! use verbatim_core_rewrite::{Cx, Peer, probe::Stage};
//! use verbatim_model::peer::{batch::Filters, step::Follow};
//!
//! async fn job(mut cx: Cx) {
//!     let filters = Filters { kinds: Vec::new(), ignored: Vec::new(), known: Vec::new() };
//!     let _ = cx.ask(Stage::Read, Peer::Listener, Follow::desktop(filters)).await;
//! }
//! ```
//!
//! The same wait for the follow's update compiles, so it is the follow the
//! compiler refuses above:
//!
//! ```
//! use verbatim_core_rewrite::{Cx, Peer, probe::Stage};
//! use verbatim_model::peer::{batch::Filters, step::Follow};
//!
//! async fn job(mut cx: Cx) {
//!     let filters = Filters { kinds: Vec::new(), ignored: Vec::new(), known: Vec::new() };
//!     let update = Follow::desktop(filters).update();
//!     let _ = cx.ask(Stage::Read, Peer::Listener, update).await;
//! }
//! ```
//!
//! Nor a record that keeps an id as a job holds it, which names nothing once
//! the job ends:
//!
//! ```compile_fail
//! use verbatim_model::peer::IdRef;
//!
//! #[derive(verbatim_names_ids::NamesIds)]
//! struct Record {
//!     node: Option<IdRef>,
//! }
//! ```
//!
//! The same record compiles with the id a record keeps:
//!
//! ```
//! use verbatim_core_rewrite::Named;
//!
//! #[derive(verbatim_names_ids::NamesIds)]
//! struct Record {
//!     node: Option<Named>,
//! }
//! ```
//!
//! Nor a record that keeps a held key, whose press's job alone owns it:
//!
//! ```compile_fail
//! use verbatim_core_rewrite::HeldKey;
//!
//! #[derive(verbatim_names_ids::NamesIds)]
//! struct Record {
//!     key: Option<HeldKey>,
//! }
//! ```
//!
//! Nor a copy of one:
//!
//! ```compile_fail
//! use verbatim_core_rewrite::HeldKey;
//!
//! fn copied(key: &HeldKey) -> HeldKey {
//!     key.clone()
//! }
//! ```
//!
//! A job may keep one:
//!
//! ```
//! use verbatim_core_rewrite::HeldKey;
//!
//! #[derive(verbatim_names_ids::NamesPlaces)]
//! struct Job {
//!     key: Option<HeldKey>,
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

pub use core::Core;
pub use features::probe;
pub use machinery::cx::{Cx, Readable};
pub use machinery::driver::{Decision, Defect, Driver, Dump, Effect, Input};
pub use machinery::ids::{Named, NotSend};
pub use machinery::keys::{HeldKey, KeyLine, KeyState, Press};
pub use machinery::links::{Peer, Serving};
pub use machinery::queue::{
    Arrival, Ended, EndedWaiting, Entry, Place, Policy, QueueView, Stay, Tag,
};
pub use machinery::speech::{Speech, SpeechItem};
pub use machinery::tickets::{Call, Due, Ends, Wake};
pub use machinery::turn::Turn;
pub use machinery::work::{Blocking, Clipboard, Shell, ShellWork, WorkDone, WorkFailed};
