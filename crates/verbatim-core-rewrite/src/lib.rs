//! The rewrite's Core (`docs/design/rewrite/design.md`, "Core's queue and
//! its async rules"): one queue of jobs, run one at a time, and the records
//! they write. It replaces `verbatim-core`.
//!
//! A job is an async function. It waits only through [`Cx::ask`],
//! [`Cx::read_event`], [`Cx::find_focus`], [`Cx::send_key_then_ask`],
//! [`Cx::run_pending`] and [`Cx::blocking`], and anything may happen meanwhile,
//! so it reads Core's records after a wait, not before. Its other calls act at
//! once, in the order they are written. A job that cannot go on gives up with
//! `?`: it says nothing, and its key goes.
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
//! A job that does not wait for a result gives the job that the result
//! becomes, and puts its ticket in a record. Dropping the ticket cancels it:
//!
//! ```
//! use std::time::Duration;
//! use verbatim_core_rewrite::{Cx, probe};
//!
//! async fn job(mut cx: Cx) {
//!     cx.due_in(Duration::ZERO, probe::fired)
//!         .keep(|core, ticket| core.features.probe.keep_due(Some(ticket)));
//!     cx.run_pending().await;
//! }
//! ```
//!
//! A delayed job carries nothing from before the delay:
//!
//! ```compile_fail
//! use std::time::Duration;
//! use verbatim_core_rewrite::{Cx, probe};
//!
//! fn job(cx: &mut Cx, name: String) {
//!     cx.due_in(Duration::ZERO, move || {
//!         drop(name);
//!         probe::fired()
//!     })
//!     .keep(|core, ticket| core.features.probe.keep_due(Some(ticket)));
//! }
//! let _ = job as fn(&mut Cx, String);
//! ```
//!
//! ```
//! use std::time::Duration;
//! use verbatim_core_rewrite::{Cx, probe};
//!
//! fn job(cx: &mut Cx, name: String) {
//!     drop(name);
//!     cx.due_in(Duration::ZERO, move || probe::fired())
//!         .keep(|core, ticket| core.features.probe.keep_due(Some(ticket)));
//! }
//! let _ = job as fn(&mut Cx, String);
//! ```
//!
//! A job keeps its ticket before it waits, or the result's job could run first:
//!
//! ```compile_fail
//! use std::time::Duration;
//! use verbatim_core_rewrite::{Cx, probe};
//!
//! async fn job(mut cx: Cx) {
//!     let due = cx.due_in(Duration::ZERO, probe::fired);
//!     cx.run_pending().await;
//!     due.keep(|core, ticket| core.features.probe.keep_due(Some(ticket)));
//! }
//! ```
//!
//! Nothing it is put in meanwhile changes that:
//!
//! ```compile_fail
//! use std::time::Duration;
//! use verbatim_core_rewrite::{Cx, probe};
//!
//! async fn job(mut cx: Cx) {
//!     let due = Some(cx.due_in(Duration::ZERO, probe::fired));
//!     cx.run_pending().await;
//!     due.map(|due| due.keep(|core, ticket| core.features.probe.keep_due(Some(ticket))));
//! }
//! ```
//!
//! ```
//! use std::time::Duration;
//! use verbatim_core_rewrite::{Cx, probe};
//!
//! async fn job(mut cx: Cx) {
//!     let due = Some(cx.due_in(Duration::ZERO, probe::fired));
//!     due.map(|due| due.keep(|core, ticket| core.features.probe.keep_due(Some(ticket))));
//!     cx.run_pending().await;
//! }
//! ```
//!
//! Nor does a job hold a ticket itself while it waits:
//!
//! ```compile_fail
//! use std::time::Duration;
//! use verbatim_core_rewrite::{Cx, probe};
//!
//! async fn job(mut cx: Cx) {
//!     let _due = cx.due_in(Duration::ZERO, probe::fired);
//!     cx.run_pending().await;
//! }
//! ```
//!
//! ```
//! use std::time::Duration;
//! use verbatim_core_rewrite::{Cx, probe};
//!
//! async fn job(mut cx: Cx) {
//!     drop(cx.due_in(Duration::ZERO, probe::fired));
//!     cx.run_pending().await;
//! }
//! ```
//!
//! A ticket leaves no record by a channel:
//!
//! ```compile_fail
//! use std::{sync::mpsc::Sender, time::Duration};
//! use verbatim_core_rewrite::{Cx, Ticket, probe};
//!
//! fn job(cx: &mut Cx, out: Sender<Ticket>) {
//!     cx.due_in(Duration::ZERO, probe::fired)
//!         .keep(move |_core, ticket| drop(out.send(ticket)));
//! }
//! let _ = job as fn(&mut Cx, Sender<Ticket>);
//! ```
//!
//! ```
//! use std::{sync::mpsc::Sender, time::Duration};
//! use verbatim_core_rewrite::{Cx, probe};
//!
//! fn job(cx: &mut Cx, out: Sender<String>) {
//!     cx.due_in(Duration::ZERO, probe::fired)
//!         .keep(move |_core, ticket| drop(out.send(format!("{ticket:?}"))));
//! }
//! let _ = job as fn(&mut Cx, Sender<String>);
//! ```
//!
//! A job says text, or parts that the speech process puts into words:
//!
//! ```
//! use verbatim_core_rewrite::{Cx, Span, Speech};
//! use verbatim_model::State;
//!
//! fn job(cx: &mut Cx, name: String) {
//!     cx.say([
//!         Span::label(name),
//!         Span::lacks(State::Selected),
//!         Span::position(1, Some(4)),
//!     ]);
//! }
//!
//! fn speech(parts: Vec<Span>) -> Speech {
//!     parts.into()
//! }
//! ```
//!
//! Speech can queue jobs as it is spoken. The job of its last mark lets go of
//! its ticket:
//!
//! ```
//! use verbatim_core_rewrite::{Cx, Speech, probe};
//!
//! fn job(cx: &mut Cx, line: String) {
//!     let speech = Speech::at_mark(probe::spoken(1)).then(line);
//!     cx.say_marked(speech)
//!         .keep(|core, speech| core.features.probe.keep_speech(1, speech));
//! }
//! let _ = job as fn(&mut Cx, String);
//! ```
//!
//! Raw segments are no speech, since one could be a mark with no job:
//!
//! ```compile_fail
//! use verbatim_core_rewrite::Speech;
//! use verbatim_model::UtteranceSegment;
//!
//! fn speech(parts: Vec<UtteranceSegment>) -> Speech {
//!     parts.into()
//! }
//! ```
//!
//! What makes a result's job takes no context, since it runs while Core's
//! records are borrowed:
//!
//! ```compile_fail
//! use verbatim_core_rewrite::{Cx, probe};
//! use verbatim_model::{peer::Plan, request::NodeWindow};
//!
//! fn job(cx: &mut Cx, window: &NodeWindow, other: Cx) {
//!     cx.call(window, Plan::new(), move |outcome| {
//!         drop(other);
//!         probe::answered(outcome)
//!     })
//!     .keep(|core, ticket| core.features.probe.keep_call(Some(ticket)));
//! }
//! let _ = job as fn(&mut Cx, &NodeWindow, Cx);
//! ```
//!
//! ```
//! use verbatim_core_rewrite::{Cx, probe};
//! use verbatim_model::{peer::Plan, request::NodeWindow};
//!
//! fn job(cx: &mut Cx, window: &NodeWindow, other: u64) {
//!     cx.call(window, Plan::new(), move |outcome| {
//!         drop(other);
//!         probe::answered(outcome)
//!     })
//!     .keep(|core, ticket| core.features.probe.keep_call(Some(ticket)));
//! }
//! let _ = job as fn(&mut Cx, &NodeWindow, u64);
//! ```
//!
//! A job asks about a thing, never a reader:
//!
//! ```compile_fail
//! use verbatim_core_rewrite::{Cx, Peer};
//! use verbatim_model::peer::Plan;
//!
//! async fn job(mut cx: Cx) {
//!     let _ = cx.ask(Peer::Listener, Plan::new()).await;
//! }
//! ```
//!
//! The listener reads the element of a UI Automation focus, and the program's
//! reader then gives its node, which can be watched:
//!
//! ```
//! use verbatim_core_rewrite::{Cx, probe};
//! use verbatim_model::peer::{IdRef, NoAnswer, Token, batch::MAX_DEPTH};
//! use verbatim_model::request::FollowGroup;
//!
//! async fn focused(mut cx: Cx, token: IdRef<Token>) -> Result<(), NoAnswer> {
//!     let heard = cx.read_event::<probe::Nothing>(&token, Vec::new(), MAX_DEPTH).await?;
//!     let node = cx.find_focus(&heard).await?;
//!     cx.watch(&node, FollowGroup::Base, probe::told)
//!         .keep(move |core, watch| core.features.probe.commit(Some(node), watch));
//!     Ok(())
//! }
//! ```
//!
//! What the listener read has no node:
//!
//! ```compile_fail
//! use verbatim_core_rewrite::{Cx, probe};
//! use verbatim_model::peer::{IdRef, NoAnswer, Token, batch::MAX_DEPTH};
//! use verbatim_model::request::FollowGroup;
//!
//! async fn focused(mut cx: Cx, token: IdRef<Token>) -> Result<(), NoAnswer> {
//!     let heard = cx.read_event::<probe::Nothing>(&token, Vec::new(), MAX_DEPTH).await?;
//!     let node = cx.find_focus(&heard).await?;
//!     cx.watch(&heard.element.node, FollowGroup::Base, probe::told)
//!         .keep(move |core, watch| core.features.probe.commit(Some(node), watch));
//!     Ok(())
//! }
//! ```
//!
//! Each step of a question has its own answer, so a job gives up only for one
//! it cannot go on without:
//!
//! ```
//! use verbatim_core_rewrite::Cx;
//! use verbatim_model::peer::step::{Caret, ReadText};
//! use verbatim_model::peer::{IdRef, NoAnswer, Plan};
//!
//! async fn job(mut cx: Cx, node: IdRef, line: ReadText, caret: Caret) -> Result<(), NoAnswer> {
//!     let mut question = Plan::new();
//!     let (line, caret) = (question.add(line), question.add(caret));
//!     let mut got = cx.ask(&node, question).await?;
//!     let line = got.get(line)?;
//!     let caret = got.get(caret).ok();
//!     drop((line, caret));
//!     Ok(())
//! }
//! ```
//!
//! What the job's key does is asked by the call that sends it. The caret is
//! read even when the watch saw no effect. This follows the caret in Notepad,
//! as `_caretMovementScriptHelper` does (`editableText.py` 181). `node` is the
//! one the focus's record watches, or its events don't count:
//!
//! ```
//! use verbatim_core_rewrite::{Cx, Span};
//! use verbatim_model::peer::batch::{CaretWait, EffectTest, Point, PointOf};
//! use verbatim_model::peer::step::{Caret, ReadText, WaitForCaret};
//! use verbatim_model::peer::{AfterKey, IdRef, NoAnswer, Node, Plan};
//! use verbatim_model::{Message, TextDetails, TextUnit};
//!
//! fn caret(node: &IdRef<Node>) -> Caret {
//!     Caret { subject: node.into(), adopt: None, char_offset: false }
//! }
//!
//! fn read(node: &IdRef<Node>, at: Point, unit: TextUnit) -> ReadText {
//!     ReadText {
//!         subject: node.into(),
//!         at,
//!         unit,
//!         movement: None,
//!         count: 1,
//!         details: TextDetails::NONE,
//!         whole: false,
//!         trim: false,
//!         char_offset: false,
//!     }
//! }
//!
//! /// `speech.py` 1755 to 1762, and `isBlank`. A line break alone is "carriage
//! /// return".
//! fn spoken(text: &str, unit: TextUnit) -> Span {
//!     let one = if text.trim().is_empty() { text } else { text.trim() };
//!     if matches!(unit, TextUnit::Character | TextUnit::Word) && one.chars().count() == 1 {
//!         Span::character(one)
//!     } else if text.chars().all(|each| " \n\r\0\u{a0}".contains(each)) {
//!         Span::message(Message::Blank)
//!     } else {
//!         Span::text(text)
//!     }
//! }
//!
//! async fn arrow(mut cx: Cx, node: IdRef<Node>, unit: TextUnit) -> Result<(), NoAnswer> {
//!     let mut start = Plan::new();
//!     let from = start.add(caret(&node));
//!     let at = start.point(&from, PointOf::Caret);
//!     let line = start.add(read(&node, at, TextUnit::Line));
//!     let mut got = cx.ask(&node, start).await?;
//!     let (from, mut lines) = (got.get(from)?, got.get(line)?);
//!     let line = lines.chunks.pop().ok_or(NoAnswer::NoSuchUnit)?;
//!     let wait = CaretWait {
//!         from: from.held,
//!         line: line.text,
//!         offset: line.offset,
//!         word: None,
//!         effect: EffectTest { unit: false, line: false }, // a deleting key: below
//!         poll_us: 10_000,
//!         bound_us: 100_000, // NVDA's; 300 ms in Windows Terminal
//!         events: true,      // false in a terminal
//!     };
//!     let (mut question, _) = AfterKey::new(WaitForCaret { subject: (&node).into(), wait });
//!     let now = question.add(caret(&node));
//!     let at = Point::Of(question.place(&now), PointOf::Caret);
//!     let text = question.add(read(&node, at, unit));
//!     let mut got = cx.send_key_then_ask(&node, question).await?;
//!     got.get(now)?;
//!     // NVDA forgets the typed word and moves the review cursor here, before it
//!     // looks at the text (`editableText.py` 174). Neither is built yet.
//!     let text = got.get(text)?.chunks.pop().ok_or(NoAnswer::NoSuchUnit)?.text;
//!     cx.say([spoken(&text, unit)]);
//!     Ok(())
//! }
//! ```
//!
//! Delete and Control+Delete give `word` and set `unit` and `line`; Backspace
//! sets `line` (`docs/parity/text.md`, "What counts as a caret key's evidence").
//!
//! No other call takes the question:
//!
//! ```compile_fail
//! use verbatim_core_rewrite::Cx;
//! use verbatim_model::peer::step::{Caret, WaitForCaret};
//! use verbatim_model::peer::{AfterKey, IdRef, NoAnswer};
//!
//! async fn job(mut cx: Cx, node: IdRef, watch: WaitForCaret, caret: Caret) -> Result<(), NoAnswer> {
//!     let (mut question, _watch) = AfterKey::new(watch);
//!     let caret = question.add(caret);
//!     let mut got = cx.ask(&node, question).await?;
//!     got.get(caret)?;
//!     Ok(())
//! }
//! ```
//!
//! Nor does the one that does not wait:
//!
//! ```compile_fail
//! use verbatim_core_rewrite::{Cx, probe};
//! use verbatim_model::{peer::AfterKey, request::NodeWindow};
//!
//! fn job(cx: &mut Cx, window: &NodeWindow, question: AfterKey) {
//!     let _ = cx.call(window, question, probe::answered);
//! }
//! ```
//!
//! It takes a plan, so it is the question the compiler refuses above:
//!
//! ```
//! use verbatim_core_rewrite::{Cx, probe};
//! use verbatim_model::{peer::Plan, request::NodeWindow};
//!
//! fn job(cx: &mut Cx, window: &NodeWindow, question: Plan) {
//!     let _ = cx.call(window, question, probe::answered);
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
pub use machinery::cx::{Cx, Readable, Unkept};
pub use machinery::driver::{Decision, Defect, Driver, Dump, Effect, InUse, Input};
pub use machinery::keys::{KeyLine, KeyState, Press};
pub use machinery::links::{Peer, Serving};
pub use machinery::queue::{Entry, WaitPoint};
pub use machinery::speech::{Marked, Span, Speech};
#[cfg(test)]
pub use machinery::thing::Desktop;
pub use machinery::thing::Thing;
pub use machinery::tickets::Ticket;
pub use machinery::work::{Blocking, Clipboard, Shell, ShellWork, WorkDone};
