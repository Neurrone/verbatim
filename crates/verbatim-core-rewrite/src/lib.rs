//! The rewrite's Core (ADR 0007, "The rewrite", "How a feature's control flow is written"): one queue of jobs, run one at a time, and the records
//! they write. It replaces `verbatim-core`.
//!
//! A job is an async function. It waits only through [`Cx::ask`],
//! [`Cx::ask_focus`], [`Cx::read_event`], [`Cx::drain`], [`Cx::sleep`],
//! [`Cx::blocking`] and a caret key's pass, and anything may happen meanwhile,
//! so it reads Core's records after a wait, not before. Its other calls act at
//! once, in the order they are written. Each call fails with its own type, which
//! `?` turns into [`GaveUp`]: a job that cannot go on says nothing, and its key
//! goes.
//!
//! ```
//! use verbatim_core_rewrite::{Core, Cx, Drain, GaveUp, Pressed};
//!
//! async fn job(mut cx: Cx, press: Pressed) -> Result<(), GaveUp> {
//!     cx.drain(Drain::Flush(press.may_flush())).await;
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
//! use verbatim_core_rewrite::{Cx, Drain, Pressed};
//!
//! async fn job(mut cx: Cx, press: Pressed) {
//!     let first = cx.drain(Drain::Flush(press.may_flush()));
//!     let second = cx.drain(Drain::Flush(press.may_flush()));
//!     first.await;
//!     second.await;
//! }
//! ```
//!
//! A fact a job keeps across a wait is kept as of its owner's generation, and
//! judged after the wait only by its owner, as a read of the job's:
//!
//! ```
//! use verbatim_core_rewrite::{Cx, Drain, FocusHandle, Pressed};
//!
//! async fn job(mut cx: Cx, press: Pressed, kept: FocusHandle) {
//!     cx.drain(Drain::Flush(press.may_flush())).await;
//!     if cx.is(&kept) {
//!         cx.say_about(&kept, "still focused");
//!     }
//! }
//! ```
//!
//! So two kept focuses are never compared by the job:
//!
//! ```compile_fail,E0369
//! use verbatim_core_rewrite::FocusHandle;
//!
//! fn same(kept: &FocusHandle, other: &FocusHandle) -> bool {
//!     kept == other
//! }
//! ```
//!
//! Nor gathered as keys:
//!
//! ```compile_fail,E0277
//! use std::collections::BTreeSet;
//! use verbatim_core_rewrite::FocusHandle;
//!
//! fn gather(kept: FocusHandle) -> BTreeSet<FocusHandle> {
//!     let mut set = BTreeSet::new();
//!     set.insert(kept);
//!     set
//! }
//! ```
//!
//! And an ancestor is asked only whether it is still the commit's, never
//! whether it is the focus:
//!
//! ```compile_fail,E0277
//! use verbatim_core_rewrite::{AncestorNode, Cx};
//!
//! fn judge(cx: &Cx, ancestor: &AncestorNode) -> bool {
//!     cx.is(ancestor)
//! }
//! ```
//!
//! Only a command's job runs what waits in the queue, as NVDA's scripts do,
//! so a job that flushes shows the press it was bound to, and no other job
//! makes what it shows:
//!
//! ```compile_fail,E0423
//! use verbatim_core_rewrite::{Cx, Drain, MayFlush};
//!
//! async fn job(mut cx: Cx) {
//!     cx.drain(Drain::Flush(&MayFlush(()))).await;
//! }
//! ```
//!
//! And only the machinery makes a press, which is not copied:
//!
//! ```compile_fail,E0599
//! use verbatim_core_rewrite::Pressed;
//!
//! fn keep(press: Pressed) -> (Pressed, Pressed) {
//!     (press.clone(), press)
//! }
//! ```
//!
//! nor made from text: a press has no serde of its own, and Core's restore
//! is the one maker of a saved one:
//!
//! ```compile_fail,E0277
//! use verbatim_core_rewrite::Pressed;
//!
//! fn made(text: &str) -> Pressed {
//!     serde_json::from_str(text).unwrap()
//! }
//! ```
//!
//! A command that does not apply to the control answers `None`, and
//! resolution goes on to the next layer with a press of its own, since a
//! press names its command:
//!
//! ```
//! use verbatim_core_rewrite::commands::{Command, Flags, Scope};
//! use verbatim_core_rewrite::features::{CommandName, editable_text::Script};
//! use verbatim_core_rewrite::objects::behaviours::Is;
//!
//! static MINE: Command = Command::new(
//!     CommandName::EditableText(Script::MoveByLine),
//!     Scope::Focus(Is::EditableText, |_focus, _press| None),
//!     &["kb:uparrow"],
//!     Flags::DEFAULT,
//! );
//! ```
//!
//! A job that does not wait for a result gives the job that the result
//! becomes, and puts its ticket in a record. Dropping the ticket cancels it:
//!
//! ```
//! use std::time::Duration;
//! use verbatim_core_rewrite::{Cx, Drain, Pressed, probe};
//!
//! async fn job(mut cx: Cx, press: Pressed) {
//!     cx.queue_after(Duration::ZERO, probe::fired)
//!         .keep(|core, ticket| core.features.probe.keep_due(Some(ticket)));
//!     cx.drain(Drain::Flush(press.may_flush())).await;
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
//!     cx.queue_after(Duration::ZERO, move || {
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
//!     cx.queue_after(Duration::ZERO, move || probe::fired())
//!         .keep(|core, ticket| core.features.probe.keep_due(Some(ticket)));
//! }
//! let _ = job as fn(&mut Cx, String);
//! ```
//!
//! A job keeps its ticket before it waits, or the result's job could run first:
//!
//! ```compile_fail
//! use std::time::Duration;
//! use verbatim_core_rewrite::{Cx, Drain, Pressed, probe};
//!
//! async fn job(mut cx: Cx, press: Pressed) {
//!     let due = cx.queue_after(Duration::ZERO, probe::fired);
//!     cx.drain(Drain::Flush(press.may_flush())).await;
//!     due.keep(|core, ticket| core.features.probe.keep_due(Some(ticket)));
//! }
//! ```
//!
//! Nothing it is put in meanwhile changes that:
//!
//! ```compile_fail
//! use std::time::Duration;
//! use verbatim_core_rewrite::{Cx, Drain, Pressed, probe};
//!
//! async fn job(mut cx: Cx, press: Pressed) {
//!     let due = Some(cx.queue_after(Duration::ZERO, probe::fired));
//!     cx.drain(Drain::Flush(press.may_flush())).await;
//!     due.map(|due| due.keep(|core, ticket| core.features.probe.keep_due(Some(ticket))));
//! }
//! ```
//!
//! ```
//! use std::time::Duration;
//! use verbatim_core_rewrite::{Cx, Drain, Pressed, probe};
//!
//! async fn job(mut cx: Cx, press: Pressed) {
//!     let due = Some(cx.queue_after(Duration::ZERO, probe::fired));
//!     due.map(|due| due.keep(|core, ticket| core.features.probe.keep_due(Some(ticket))));
//!     cx.drain(Drain::Flush(press.may_flush())).await;
//! }
//! ```
//!
//! Nor does a job hold a ticket itself while it waits:
//!
//! ```compile_fail
//! use std::time::Duration;
//! use verbatim_core_rewrite::{Cx, Drain, Pressed, probe};
//!
//! async fn job(mut cx: Cx, press: Pressed) {
//!     let _due = cx.queue_after(Duration::ZERO, probe::fired);
//!     cx.drain(Drain::Flush(press.may_flush())).await;
//! }
//! ```
//!
//! ```
//! use std::time::Duration;
//! use verbatim_core_rewrite::{Cx, Drain, Pressed, probe};
//!
//! async fn job(mut cx: Cx, press: Pressed) {
//!     drop(cx.queue_after(Duration::ZERO, probe::fired));
//!     cx.drain(Drain::Flush(press.may_flush())).await;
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
//!     cx.queue_after(Duration::ZERO, probe::fired)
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
//!     cx.queue_after(Duration::ZERO, probe::fired)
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
//! use verbatim_protocol::peer::{NodeWindow, Plan};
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
//! use verbatim_protocol::peer::{NodeWindow, Plan};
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
//! ```compile_fail,E0277
//! use verbatim_core_rewrite::{Cx, Peer};
//! use verbatim_protocol::peer::Plan;
//!
//! async fn job(mut cx: Cx) {
//!     let _ = cx.ask(Peer::Listener, Plan::new()).await;
//! }
//! ```
//!
//! Core reads, commits and watches the focus itself, then runs the
//! `FocusEntered` list for each ancestor entered and the `GainFocus` list. A
//! handler is an async function with the same shape for every kind, placed
//! in its kind's list in `features/events.rs`. It is lent the control as an
//! [`On`] and asks about the focus through its handle, whose steps
//! [`FocusPlan::about`] lends a subject. This announces the window and the
//! focus after a switch, as `event_focusEntered` and `event_gainFocus` do
//! (`NVDAObjects/__init__.py` 1358 to 1370), by name; the default
//! announcement says the focus's selection or caret line after it, which
//! the text steps on the focus's node read:
//!
//! ```
//! use verbatim_core_rewrite::{Cx, Ended, Entered, Gained, On, Verdict};
//!
//! async fn focus_entered(cx: &mut Cx, _on: &On, ancestor: &Entered) -> Result<Verdict, Ended> {
//!     if let Some(name) = ancestor.presented().name().and_then(|name| name.text()) {
//!         cx.say(name.to_owned());
//!     }
//!     Ok(Verdict::Pass)
//! }
//!
//! async fn gain_focus(cx: &mut Cx, _on: &On, focus: &Gained) -> Result<Verdict, Ended> {
//!     let name = focus.presented().name().and_then(|name| name.text());
//!     cx.say(name.unwrap_or_default().to_owned());
//!     Ok(Verdict::Pass)
//! }
//! ```
//!
//! `Gained` holds no ancestors, so none is announced twice:
//!
//! ```compile_fail,E0599
//! use verbatim_core_rewrite::{Cx, Ended, Gained, On, Verdict};
//!
//! async fn gain_focus(cx: &mut Cx, _on: &On, focus: &Gained) -> Result<Verdict, Ended> {
//!     for ancestor in focus.ancestors() {
//!         let name = ancestor.presented().name().and_then(|name| name.text());
//!         cx.say(name.unwrap_or_default().to_owned());
//!     }
//!     Ok(Verdict::Pass)
//! }
//! ```
//!
//! A stop names its reason:
//!
//! ```compile_fail,E0533
//! use verbatim_core_rewrite::{Cx, Ended, NameChange, On, Verdict};
//!
//! async fn name_change(_cx: &mut Cx, _on: &On, _: &NameChange) -> Result<Verdict, Ended> {
//!     Ok(Verdict::Stop)
//! }
//! ```
//!
//! A handler's kind is its list's: a value change's handler is no state
//! change's.
//!
//! ```compile_fail,E0308
//! use verbatim_core_rewrite::{Cx, Ended, Handler, On, StateChange, ValueChange, Verdict};
//!
//! async fn beep(_cx: &mut Cx, _on: &On, _: &ValueChange) -> Result<Verdict, Ended> {
//!     Ok(Verdict::Pass)
//! }
//! let _: Handler<StateChange> = |cx, on, change| Box::pin(beep(cx, on, change));
//! ```
//!
//! An event's data is made only by Core, so no handler is called by hand:
//!
//! ```compile_fail,E0451
//! use verbatim_core_rewrite::StateChange;
//! use verbatim_core_rewrite::features::announcement::Presented;
//!
//! let _ = StateChange { presented: Presented::default(), gained: Default::default(), lost: Default::default() };
//! ```
//!
//! and what was said of a control is seen only through an event's diff, the
//! states it `gained` and `lost`:
//!
//! ```compile_fail,E0624
//! use verbatim_core_rewrite::{Core, Cx};
//!
//! fn said(cx: &Cx) {
//!     cx.read(|core: &Core| core.focus().reported_mut(todo!()).is_some());
//! }
//! ```
//!
//! A handler that must have another event handled runs it itself, as NVDA's
//! handlers call it: [`Cx::run_control_handlers`] for a direct call
//! `obj.event_x()`, [`Cx::run_event`] for `executeEvent`, and
//! [`Cx::focus_now`] for an executed focus, which ends the job through `?`.
//! Browse mode's replay of the ancestors entered goes on past one that fails,
//! as NVDA's `try` around each does (`browseMode.py` 2216 to 2219):
//!
//! ```
//! use verbatim_core_rewrite::{Cx, Ended, Entered, On};
//!
//! async fn replay(cx: &mut Cx, entered: &[On]) -> Result<(), Ended> {
//!     for ancestor in entered {
//!         match cx.run_control_handlers::<Entered>(ancestor).await {
//!             Ok(()) | Err(Ended::GaveUp(_)) => {}
//!             Err(refocused) => return Err(refocused),
//!         }
//!     }
//!     Ok(())
//! }
//! ```
//!
//! A run's result is not dropped, since a refocus inside it must end the
//! caller too:
//!
//! ```compile_fail
//! #![deny(unused_must_use)]
//! use verbatim_core_rewrite::{Cx, Ended, On, Show, Verdict};
//!
//! async fn shown(cx: &mut Cx, on: &On) -> Result<Verdict, Ended> {
//!     cx.run_event::<Show>(on).await;
//!     Ok(Verdict::Pass)
//! }
//! ```
//!
//! An event NVDA queues instead, by `queueEvent`, is [`Cx::raise`]d behind
//! what waits, and [`Cx::event_waits`] is its `isPendingEvents`:
//!
//! ```
//! use verbatim_core_rewrite::{Cx, On, StateChange, ValueChange};
//!
//! /// `script_collapseOrExpand` (`sysListView32.py` 434 to 436).
//! fn collapsed(cx: &mut Cx, group: On) {
//!     cx.raise::<StateChange>(group);
//! }
//!
//! /// `Edit.event_caret`'s test (`window/edit.py` 1079).
//! fn text_is_to_change(cx: &Cx, edit: &On) -> bool {
//!     cx.event_waits::<ValueChange>(Some(edit))
//! }
//! ```
//!
//! A focus is none of these: it joins as the last queued focus, and has a
//! check of its own.
//!
//! ```compile_fail,E0277
//! use verbatim_core_rewrite::{Cx, Gained};
//!
//! fn waits(cx: &Cx) -> bool {
//!     cx.event_waits::<Gained>(None)
//! }
//! ```
//!
//! ```compile_fail,E0277
//! use verbatim_core_rewrite::{Cx, Gained, On};
//!
//! fn raised(cx: &mut Cx, on: On) {
//!     cx.raise::<Gained>(on);
//! }
//! ```
//!
//! Only [`Cx::focus_now`] makes a [`Refocused`]:
//!
//! ```compile_fail,E0423
//! use verbatim_core_rewrite::{Ended, Refocused};
//!
//! let _ = Ended::Refocused(Refocused(()));
//! ```
//!
//! No feature takes a focus's tell, and no question is about one:
//!
//! ```compile_fail,E0277
//! use verbatim_core_rewrite::{Cx, GaveUp};
//! use verbatim_protocol::peer::{Plan, UiaFocusTell};
//!
//! async fn told(mut cx: Cx, tell: UiaFocusTell, plan: Plan) -> Result<(), GaveUp> {
//!     cx.ask(&tell, plan).await?;
//!     Ok(())
//! }
//! ```
//!
//! Nor is a result kept about an event's control, which may be the focus and
//! would outlive it:
//!
//! ```compile_fail,E0277
//! use verbatim_core_rewrite::{Cx, On, probe};
//! use verbatim_protocol::peer::Plan;
//!
//! fn job(cx: &mut Cx, on: &On, plan: Plan) {
//!     let _ = cx.call(on, plan, probe::answered);
//! }
//! let _ = job as fn(&mut Cx, &On, Plan);
//! ```
//!
//! Nor does a plain plan name the focus, whose result nothing would drop when
//! the focus moves:
//!
//! ```compile_fail,E0277
//! use verbatim_core_rewrite::FocusNode;
//! use verbatim_protocol::peer::{Plan, step::Activate};
//!
//! fn act(plan: &mut Plan, focus: &FocusNode) {
//!     plan.add(Activate { subject: focus.into() });
//! }
//! ```
//!
//! A result about the focus is kept for it, and the next commit of another
//! control drops it:
//!
//! ```
//! # #[cfg(feature = "sim")]
//! # mod example {
//! use verbatim_core_rewrite::features::FocusSlot;
//! use verbatim_core_rewrite::{Cx, FocusNode, probe};
//! use verbatim_protocol::peer::step::Activate;
//!
//! fn act(cx: &mut Cx, focus: &FocusNode) {
//!     let mut asked = focus.plan();
//!     // A plain window has no action, and is not asked.
//!     if asked.about_action(|subject| Activate { subject }).is_ok() {
//!         cx.call_focus(asked, probe::answered).keep_for(FocusSlot::Probe);
//!     }
//! }
//! # }
//! ```
//!
//! Each step of a question has its own answer, so a job gives up only for one
//! it cannot go on without:
//!
//! ```
//! use verbatim_core_rewrite::{Cx, GaveUp};
//! use verbatim_protocol::peer::step::{Caret, ReadText};
//! use verbatim_protocol::peer::{Plan, NodeRef};
//!
//! async fn job(mut cx: Cx, node: NodeRef, line: ReadText, caret: Caret) -> Result<(), GaveUp> {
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
//! A caret key's job reads the caret, sends its key and waits for the key's
//! effect in passes of NVDA's `_hasCaretMoved` (`editableText.py` 70 to
//! 162), each pass one read of the focus the key was pressed on; the unit at the caret is said even when no
//! pass saw an effect. This follows the caret in Notepad, as
//! `_caretMovementScriptHelper` does (`editableText.py` 181):
//!
//! ```
//! use verbatim_core_rewrite::{CaretStart, Cx, FocusNode, GaveUp, Silent, Span};
//! use verbatim_core_rewrite::{has_caret_moved, read_caret};
//! use verbatim_protocol::peer::batch::{EffectTest, Point, PointOf, Subject};
//! use verbatim_protocol::peer::TextNodeRef;
//! use verbatim_protocol::peer::step::{Caret, ReadText};
//! use verbatim_model::{TextDetails, TextUnit};
//!
//! fn caret(subject: Subject<TextNodeRef>) -> Caret {
//!     Caret { subject, char_offset: false }
//! }
//!
//! fn read(subject: Subject<TextNodeRef>, at: Point, unit: TextUnit) -> ReadText {
//!     ReadText {
//!         subject,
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
//! async fn arrow(mut cx: Cx, on: FocusNode, unit: TextUnit) -> Result<(), GaveUp> {
//!     let mut start = on.plan();
//!     let from = start.about_text(caret)?;
//!     let at = start.point(&from, PointOf::Caret)?;
//!     let line = start.about_text(|subject| read(subject, at, TextUnit::Line))?;
//!     let mut got = cx.ask_focus(start).await?;
//!     let (from, mut lines) = (got.get(from)?, got.get(line)?);
//!     let line = lines.chunks.into_last();
//!     let start = CaretStart::new(
//!         from.held,
//!         line.text,
//!         line.offset,
//!         EffectTest { unit: false, line: false }, // a deleting key: below
//!     );
//!     cx.send_caret_key()?;
//!     // NVDA's timeout multiplier, 3 in Windows Terminal, and whether caret
//!     // events count, which they do not in a terminal.
//!     let waited = match has_caret_moved(&mut cx, &on, &start, (1, true)).await {
//!         Ok(waited) => waited,
//!         Err(Silent::GaveUp(why)) => return Err(why),
//!         Err(Silent::DesktopSwitch) => return Ok(()),
//!     };
//!     let Some(at) = (match waited.at() {
//!         Some(at) => Some(at),
//!         None => read_caret(&mut cx, &on).await?,
//!     }) else {
//!         return Ok(());
//!     };
//!     let mut question = on.plan();
//!     let text = question.about_text(|subject| read(subject, at.point(), unit))?;
//!     let chunk = cx.ask_focus(question).await?.get(text)?.chunks.into_last();
//!     cx.say([Span::text(&chunk.text)]);
//!     Ok(())
//! }
//! ```
//!
//! Delete and Control+Delete set `unit` and `line`; Backspace sets `line`
//! (`docs/parity/text.md`, "What counts as a caret key's evidence").
//!
//! The wait reads only the focus it was given, never a node of the job's
//! choosing:
//!
//! ```compile_fail,E0308
//! use verbatim_core_rewrite::{CaretStart, Cx, GaveUp, has_caret_moved};
//! use verbatim_protocol::peer::{NodeRef};
//!
//! async fn job(mut cx: Cx, node: NodeRef, start: CaretStart) -> Result<(), GaveUp> {
//!     let _ = has_caret_moved(&mut cx, &node, &start, (1, true)).await;
//!     Ok(())
//! }
//! ```
//!
//! and only the wait asks a pass, whose ask a command ends:
//!
//! ```compile_fail,E0624
//! use verbatim_core_rewrite::{Cx, FocusNode};
//!
//! async fn job(mut cx: Cx, on: FocusNode) {
//!     let _ = cx.caret_pass(on.plan()).await;
//! }
//! ```
//!
//! Core's rig has an event of a follow written only by an outpost with a
//! program, its `AppOutpost` (under the `sim` feature), so a test's
//! follow sent by the listener does not compile:
//!
//! ```compile_fail,E0308
//! use verbatim_core_rewrite::{AppOutpost, Peer, Reducer};
//! use verbatim_protocol::peer::{ReaderOutpostTell, RequestNumber};
//!
//! fn followed(reducer: &Reducer, follow: RequestNumber, tell: ReaderOutpostTell) {
//!     let _ = AppOutpost::follow_event(Peer::Listener, reducer, follow, tell);
//! }
//! ```
//!
//! ```
//! use verbatim_core_rewrite::{AppOutpost, Reducer};
//! use verbatim_protocol::peer::{ReaderOutpostTell, ProcessRun, RequestNumber};
//!
//! fn followed(reducer: &Reducer, run: ProcessRun, follow: RequestNumber, tell: ReaderOutpostTell) {
//!     let _ = AppOutpost::follow_event(AppOutpost::of(run), reducer, follow, tell);
//! }
//! ```
//!
//! Tier: logic. It has no thread: Core's shell steps it on Core's thread, and the replay steps the same reducer. Start reading at `machinery/`, then `features/`.
//!
//! - `Reducer::step` takes one input and returns the effects for the shell in order, so Core is a function of its inputs with the time given.
//! - The reducer's records are borrowed for one call at a time, and no code that holds a `Cx` runs meanwhile, which the `compile_fail` examples above pin.
//! - A request leaves the table of requests out to a peer once, by one of its endings, and each ending hands its owner the one answer.
//! - An utterance whose key is older than the newest key is dropped, and so is its press's key if the hook held it.
//! - A peer that goes silent is pinged and then ended, and one that ends is run again at once after its first failure and after a doubling wait after that.
//! - Core's records are one root, `Core`, saved only by `Core::save` with the reducer's `Quiet`, given only at a quiet turn, and restored by `Reducer::restore`; what in them is not plain data, the drop tokens, the shared references with what Core holds of each run, the idle waiters' replies, a press and a kept fact's stamp, is saved by `machinery/saved.rs`. A press, an `AsOf` and its `Generation` have no serde of their own; their one saver and maker is the crate's `Held`, which refuses outside a save's or a restore's scope, and a `CoreRef` is restored only from the protocol's `RestoredObjects`. The makers that remain are the machinery's, `Pressed::fixture` for a test or a replay, and a record that holds them, as `On`, read back from text, which refuses outside a restore's scope.

#![forbid(unsafe_code)]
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
mod handlers;
mod machinery;
pub mod objects;
#[cfg(any(test, feature = "sim"))]
pub mod sim;
#[cfg(test)]
mod tests;

pub use core::{Core, NotSend};
pub use features::announcement::{Change, Rewrite};
#[cfg(any(test, feature = "sim"))]
pub use features::probe;
pub use machinery::caret::{CaretAt, CaretStart, Silent, Waited, has_caret_moved, read_caret};
pub use machinery::commands::{self, Emulated, Pressed};
pub use machinery::cx::{Cx, Readable, Unkept, UnkeptFocus};
pub use machinery::drain::{Drain, MayFlush};
pub use machinery::dump::{
    DumpAnswer, DumpEnd, DumpFailed, Dumped, DumpedNode, DumpedProperties, Location,
};
pub use machinery::event::{Event, EventElement, EventMsaa, EventObject};
pub use machinery::events::{
    Because, Cause, Ended, HandedKind, HandedOn, HandedTo, Handler, HookId, OnCancel, Outcome,
    Refocused, RuleId, Ruling, Start, Verdict,
};
pub use machinery::failure::{GaveUp, KeyEffect, NeverSent, OrEmpty, WorkFailed};
pub use machinery::focus::{
    AncestorNode, Focus, FocusHandle, FocusNode, FocusPlan, KeptNode, KeptPlan, Review,
};
pub use machinery::focus::{Committed, ReportedAncestry, ReportedEntry, ReportedFocus};
pub use machinery::harness::{
    Answer, Answered, ControlInput, HarnessNumber, Idleness, Outstanding, Reply,
};
pub use machinery::keys::{KeySpeech, KeyState, Press, UnsentKeys, hooked};
pub use machinery::kinds::Teller;
#[cfg(any(test, feature = "sim"))]
pub use machinery::links::AppOutpost;
pub use machinery::links::{
    Address, ChildKind, Integrity, LaunchTicket, Open, Peer, Sending, Serving, ToChild,
};
pub use machinery::queue::{Asks, Entry, Path, Unsaid, WaitPoint};
pub use machinery::reducer::{
    AskedRequest, Busy, Decision, Defect, Dump, Effect, InUse, Input, Leaving, NotKept, NotQuiet,
    PlanFault, QueueReport, Quiet, Reducer, Restored, Severity, SpeechProgress, Spent, Unopened,
    WatchEnd,
};
pub use machinery::saved::{AnswerSink, RestoredStray, Restoring, Saved, Unrestorable, Unsaved};
pub use machinery::settings;
pub use machinery::speech::{Marked, Span, Speech};
pub use machinery::started::{Started, StartedPlace};
pub use machinery::status::{OutpostState, OutpostStatus, Status};
pub use machinery::text::{HeldRange, TextPos};
#[cfg(test)]
pub use machinery::thing::Thing;
pub use machinery::tickets::{Ticket, Wake};
pub use machinery::what::{
    Alert, Caret, Carried, DescriptionChange, ElementSelected, Entered, Gained, Hide, Made,
    MadeByCore, NameChange, Notification, On, Runnable, Selection, SelectionAdd, SelectionRemove,
    SelectionWithin, Show, StateChange, TextChange, ValueChange, What, WindowOpened,
};
pub use machinery::work::{Asked, Work, WorkAnswer, WorkAnswered};
pub use machinery::work::{
    Blocking, Clipboard, FocusWindowRead, PointerMove, PointerMoved, ScreenPoint, ScreenRect,
    Shell, ShellWork, StartWindow, WindowRead, WorkDone,
};
