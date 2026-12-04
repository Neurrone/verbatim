//! The rewrite's Core (`docs/design/rewrite/design.md`, "Core's queue and
//! its async rules"): one queue of jobs, run one at a time, and the records
//! they write. It replaces `verbatim-core`.
//!
//! A job is an async function. It waits only through [`Cx::ask`],
//! [`Cx::send_key_then_ask`], [`Cx::run_pending`] and [`Cx::blocking`], and
//! anything may happen meanwhile, so it reads Core's records after a wait, not
//! before. Its other calls act at once, in the order they are written. A job
//! that cannot go on gives up with `?`: it says nothing, and its key goes.
//!
//! ```
//! use verbatim_core_rewrite::{Core, Cx};
//! use verbatim_model::peer::NoAnswer;
//!
//! async fn job(mut cx: Cx) -> Result<(), NoAnswer> {
//!     cx.run_pending().await;
//!     cx.send_key()?;
//!     let now = cx.read(Core::now);
//!     cx.say(format!("{now:?}"));
//!     Ok(())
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
//! use verbatim_core_rewrite::{Cx, Desktop};
//! use verbatim_model::peer::{batch::Filters, step::Follow};
//!
//! async fn job(mut cx: Cx) {
//!     let filters = Filters { kinds: Vec::new(), ignored: Vec::new(), known: Vec::new() };
//!     let _ = cx.ask(Desktop, Follow::desktop(filters)).await;
//! }
//! ```
//!
//! The same wait for a change of its filters compiles, so it is the follow
//! the compiler refuses above:
//!
//! ```
//! use verbatim_core_rewrite::{Cx, Desktop};
//! use verbatim_model::peer::{batch::Filters, step::ChangeFilters};
//!
//! async fn job(mut cx: Cx) {
//!     let filters = Filters { kinds: Vec::new(), ignored: Vec::new(), known: Vec::new() };
//!     let _ = cx.ask(Desktop, ChangeFilters::new(filters)).await;
//! }
//! ```
//!
//! A job asks about a thing, never a reader:
//!
//! ```compile_fail
//! use verbatim_core_rewrite::{Cx, Peer};
//! use verbatim_model::peer::{batch::Filters, step::ChangeFilters};
//!
//! async fn job(mut cx: Cx) {
//!     let filters = Filters { kinds: Vec::new(), ignored: Vec::new(), known: Vec::new() };
//!     let _ = cx.ask(Peer::Listener, ChangeFilters::new(filters)).await;
//! }
//! ```
//!
//! What the job's key does is asked by the call that sends it:
//!
//! ```
//! use verbatim_core_rewrite::{Cx, Desktop};
//! use verbatim_model::peer::{AfterKey, step::WaitForCaret};
//!
//! async fn job(mut cx: Cx, watch: WaitForCaret) {
//!     let (question, _watch) = AfterKey::new(watch);
//!     let _ = cx.send_key_then_ask(Desktop, question).await;
//! }
//! ```
//!
//! So no other call takes the question:
//!
//! ```compile_fail
//! use verbatim_core_rewrite::{Cx, Desktop};
//! use verbatim_model::peer::{AfterKey, step::WaitForCaret};
//!
//! async fn job(mut cx: Cx, watch: WaitForCaret) {
//!     let (question, _watch) = AfterKey::new(watch);
//!     let _ = cx.ask(Desktop, question).await;
//! }
//! ```
//!
//! Nor does a record's:
//!
//! ```compile_fail
//! use verbatim_core_rewrite::{Cx, Desktop, features::RecordKey};
//! use verbatim_model::peer::AfterKey;
//!
//! fn job(cx: &mut Cx, question: AfterKey) {
//!     let _ = cx.call(Desktop, question, RecordKey::Probe);
//! }
//! ```
//!
//! It takes a plan, so it is the question the compiler refuses above:
//!
//! ```
//! use verbatim_core_rewrite::{Cx, Desktop, features::RecordKey};
//! use verbatim_model::peer::Plan;
//!
//! fn job(cx: &mut Cx, question: Plan) {
//!     let _ = cx.call(Desktop, question, RecordKey::Probe);
//! }
//! ```
//!
//! Its watch stays in it, and more steps may be added behind:
//!
//! ```
//! use verbatim_model::peer::{AfterKey, step::Caret};
//!
//! fn add(mut question: AfterKey, step: Caret) -> AfterKey {
//!     question.add(step);
//!     question
//! }
//! ```
//!
//! ```compile_fail
//! use verbatim_model::peer::{AfterKey, Plan, step::Caret};
//!
//! fn add(mut question: AfterKey, step: Caret) -> Plan {
//!     question.add(step);
//!     question.0
//! }
//! ```
//!
//! An ordinary plan takes no caret watch, as it takes any other step:
//!
//! ```compile_fail
//! use verbatim_model::peer::{Plan, step::WaitForCaret};
//!
//! fn add(plan: &mut Plan, step: WaitForCaret) {
//!     plan.add(step);
//! }
//! ```
//!
//! ```
//! use verbatim_model::peer::{Plan, step::Caret};
//!
//! fn add(plan: &mut Plan, step: Caret) {
//!     plan.add(step);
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
pub use machinery::queue::{Entry, WaitPoint};
pub use machinery::speech::{Speech, SpeechItem};
pub use machinery::thing::{Desktop, Thing};
pub use machinery::tickets::{Call, Due, Wake};
pub use machinery::work::{Blocking, Clipboard, Shell, ShellWork, WorkDone};
