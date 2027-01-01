//! The rewrite's Core (ADR 0007, "The rewrite", "How a feature's control flow is written"): one queue of jobs, run one at a time, and the records
//! they write.
//!
//! A job is an async function. It waits only through [`Cx::ask`],
//! [`Cx::ask_node`], [`Cx::read_event`], [`Cx::drain`], [`Cx::sleep`],
//! [`Cx::blocking`] and a caret key's pass, and anything may happen meanwhile,
//! so it reads Core's records after a wait, not before. Its other calls act at
//! once, in the order they are written. Each call fails with its own type, which
//! `?` turns into [`GaveUp`]: a job that cannot go on says nothing, and its key
//! goes.
//!
//! A feature asks the focus one step, such as the read of a property, with
//! `cx.one`, and reads one unit of its text to speak with `cx.one_text`. Several
//! steps about one control go in one [`NodePlan`], asked with [`Cx::ask_node`];
//! [`Cx::ask`] is for any other node, an event's object or a window.
//!
//! ```
//! use verbatim_core::{Core, Cx, Drain, GaveUp, Pressed};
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
//! use verbatim_core::Cx;
//!
//! fn job(cx: &mut Cx, other: u64) {
//!     cx.change(move |_core| drop(other));
//!     cx.read(|_core| 1);
//!     cx.read_for(|_core, other| *other, other);
//! }
//! let _ = job as fn(&mut Cx, u64);
//! ```
//!
//! A change takes no context, since Core's records are borrowed meanwhile. A
//! read captures nothing and is given no context, and hands no fact that is not
//! `Send` out of Core's records. Nor does a job join two waits, each of which
//! holds its context.
//!
//! A fact a job keeps across a wait is kept as of its owner's generation, and
//! judged after the wait only by its owner, as a read of the job's:
//!
//! ```
//! use verbatim_core::{Cx, Drain, FocusHandle, Pressed};
//!
//! async fn job(mut cx: Cx, press: Pressed, kept: FocusHandle) {
//!     cx.drain(Drain::Flush(press.may_flush())).await;
//!     if cx.is(&kept) {
//!         cx.say_about(&kept, "still focused");
//!     }
//! }
//! ```
//!
//! So two kept focuses are never compared by the job, nor gathered as keys, and
//! an ancestor is asked only whether it is still the commit's, never whether it
//! is the focus.
//!
//! Only a command's job runs what waits in the queue, as NVDA's scripts do,
//! so a job that flushes shows the press it was bound to, and no other job
//! makes what it shows. Only the machinery makes a press, which is not copied,
//! nor made from text: a press has no serde of its own, and Core's restore is
//! the one maker of a saved one.
//!
//! A command that does not apply to the control answers `None`, and
//! resolution goes on to the next layer with a press of its own, since a
//! press names its command:
//!
//! ```
//! use verbatim_core::commands::{Command, Flags, KeyPasses, Scope};
//! use verbatim_core::features::{CommandName, editable_text::Script};
//! use verbatim_core::control_behaviours::behaviours::Is;
//!
//! static MINE: Command = Command::new(
//!     CommandName::EditableText(Script::MoveByLine),
//!     Scope::Focus(Is::EditableText, KeyPasses::Held, |_focus, _press| None),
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
//! use verbatim_core::{Cx, Drain, Pressed, probe};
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
//! ```
//! use std::time::Duration;
//! use verbatim_core::{Cx, probe};
//!
//! fn job(cx: &mut Cx, name: String) {
//!     drop(name);
//!     cx.queue_after(Duration::ZERO, move || probe::fired())
//!         .keep(|core, ticket| core.features.probe.keep_due(Some(ticket)));
//! }
//! let _ = job as fn(&mut Cx, String);
//! ```
//!
//! A job keeps its ticket before it waits, or the result's job could run first,
//! and nothing it is put in meanwhile changes that:
//!
//! ```
//! use std::time::Duration;
//! use verbatim_core::{Cx, Drain, Pressed, probe};
//!
//! async fn job(mut cx: Cx, press: Pressed) {
//!     let due = Some(cx.queue_after(Duration::ZERO, probe::fired));
//!     due.map(|due| due.keep(|core, ticket| core.features.probe.keep_due(Some(ticket))));
//!     cx.drain(Drain::Flush(press.may_flush())).await;
//! }
//! ```
//!
//! Nor does a job hold a ticket itself while it waits, so one it does not keep
//! is dropped first:
//!
//! ```
//! use std::time::Duration;
//! use verbatim_core::{Cx, Drain, Pressed, probe};
//!
//! async fn job(mut cx: Cx, press: Pressed) {
//!     drop(cx.queue_after(Duration::ZERO, probe::fired));
//!     cx.drain(Drain::Flush(press.may_flush())).await;
//! }
//! ```
//!
//! A ticket leaves no record by a channel, though what is made from it may:
//!
//! ```
//! use std::{sync::mpsc::Sender, time::Duration};
//! use verbatim_core::{Cx, probe};
//!
//! fn job(cx: &mut Cx, out: Sender<String>) {
//!     cx.queue_after(Duration::ZERO, probe::fired)
//!         .keep(move |_core, ticket| drop(out.send(format!("{ticket:?}"))));
//! }
//! let _ = job as fn(&mut Cx, Sender<String>);
//! ```
//!
//! A job says text, or parts that speech puts into words:
//!
//! ```
//! use verbatim_core::{Cx, Span, Speech};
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
//! use verbatim_core::{Cx, Speech, probe};
//!
//! fn job(cx: &mut Cx, line: String) {
//!     let speech = Speech::at_mark(probe::spoken(1)).then(line);
//!     cx.say_marked(speech)
//!         .keep(|core, speech| core.features.probe.keep_speech(1, speech));
//! }
//! let _ = job as fn(&mut Cx, String);
//! ```
//!
//! Raw segments are no speech, since one could be a mark with no job.
//!
//! What makes a result's job takes no context, since it runs while Core's
//! records are borrowed:
//!
//! ```
//! use verbatim_core::{Cx, probe};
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
//! A job asks about a thing, never a reader.
//!
//! Core reads, commits and watches the focus itself, then runs the
//! `FocusEntered` list for each ancestor entered and the `GainFocus` list. A
//! handler is an async function with the same shape for every kind, placed
//! in its kind's list in `features/events.rs`. It is lent the control as an
//! [`On`] and asks about the focus through its handle, whose steps
//! [`NodePlan::about`] lends a subject. This announces the window and the
//! focus after a switch, as `event_focusEntered` and `event_gainFocus` do
//! (`NVDAObjects/__init__.py` 1358 to 1370), by name; the default
//! announcement says the focus's selection or caret line after it, which
//! the text steps on the focus's node read:
//!
//! ```
//! use verbatim_core::{Cx, Ended, Entered, Gained, On, Verdict};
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
//! `Gained` holds no ancestors, so none is announced twice.
//!
//! A stop names its reason.
//!
//! A handler's kind is its list's: a value change's handler is no state
//! change's.
//!
//! An event's data is made only by Core, so no handler is called by hand, and
//! what was said of a control is seen only through an event's diff, the states
//! it `gained` and `lost`.
//!
//! A handler that must have another event handled runs it itself, as NVDA's
//! handlers call it: [`Cx::run_control_handlers`] for a direct call
//! `obj.event_x()`, [`Cx::run_event`] for `executeEvent`, and
//! [`Cx::focus_now`] for an executed focus, which ends the job through `?`.
//! Browse mode's replay of the ancestors entered goes on past one that fails,
//! as NVDA's `try` around each does (`browseMode.py` 2216 to 2219):
//!
//! ```
//! use verbatim_core::{Cx, Ended, Entered, On};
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
//! caller too.
//!
//! An event NVDA queues instead, by `queueEvent`, is [`Cx::raise`]d behind
//! what waits, and [`Cx::event_waits`] is its `isPendingEvents`:
//!
//! ```
//! use verbatim_core::{Cx, On, StateChange, ValueChange};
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
//! check of its own, so it is neither raised nor asked after as waiting.
//!
//! Only [`Cx::focus_now`] makes a [`Refocused`].
//!
//! No feature takes a focus's tell, and no question is about one.
//!
//! Nor is a result kept about an event's control, which may be the focus and
//! would outlive it.
//!
//! Nor does a plain plan name the focus, whose result nothing would drop when
//! the focus moves.
//!
//! A result about the focus is kept for it, and the next commit of another
//! control drops it:
//!
//! ```
//! # #[cfg(feature = "sim")]
//! # mod example {
//! use verbatim_core::features::FocusSlot;
//! use verbatim_core::{Cx, FocusNode, probe};
//! use verbatim_protocol::peer::step::Activate;
//!
//! fn act(cx: &mut Cx, focus: &FocusNode) {
//!     let act = cx.call_focus(
//!         focus,
//!         |asked| asked.about_action(|subject| Activate { subject }),
//!         |_act, got| probe::answered(got),
//!     );
//!     // A plain window has no action, and is not asked.
//!     if let Ok(act) = act {
//!         act.keep_for(FocusSlot::Probe);
//!     }
//! }
//! # }
//! ```
//!
//! Each step of a question has its own answer, so a job gives up only for one
//! it cannot go on without:
//!
//! ```
//! use verbatim_core::{Cx, GaveUp};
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
//! use verbatim_core::{CaretStart, Cx, FocusNode, GaveUp, Silent, Span};
//! use verbatim_core::{has_caret_moved, read_caret};
//! use verbatim_protocol::peer::batch::{EffectTest, Point, PointOf, Subject};
//! use verbatim_protocol::peer::TextNodeRef;
//! use verbatim_protocol::peer::step::{Caret, ReadText};
//! use verbatim_model::TextUnit;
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
//!     let mut got = cx.ask_node(start).await?;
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
//!     let chunk = cx.ask_node(question).await?.get(text)?.chunks.into_last();
//!     cx.say([Span::text(&chunk.text)]);
//!     Ok(())
//! }
//! ```
//!
//! Delete and Control+Delete set `unit` and `line`; Backspace sets `line`
//! (`docs/parity/text.md`, "What counts as a caret key's evidence").
//!
//! The wait reads only the focus it was given, never a node of the job's
//! choosing, and only the wait asks a pass, whose ask a command ends.
//!
//! Core's rig has an event of a follow written only by an outpost with a
//! program, its `AppOutpost` (under the `sim` feature), and never by the
//! listener:
//!
//! ```
//! use verbatim_core::{AppOutpost, Reducer};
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
//! - What Core has done outside its thread is a `ShellAct`, what another thread posts it back a `Posted`, and what it only tells a `Tell`, all declared in `machinery/reducer/acts.rs`; which thread takes one is said by its shell, never here.
//! - The reducer's records are borrowed for one call at a time, and no code that holds a `Cx` runs meanwhile.
//! - A request leaves the table of requests out to a peer once, by one of its endings, and each ending hands its owner the one answer.
//! - An utterance whose key is older than the newest key is dropped, and so is its press's key if the hook held it.
//! - Each control that Core tracks is one entry of the table in `machinery/tracked_controls.rs`, which a record holds by a token that counts itself; the one function that changes such a record removes what none holds as it returns.
//! - A peer that goes silent is pinged and then ended, and one that ends is run again at once after its first failure and after a doubling wait after that.
//! - Core's records are one root, `Core`, saved only by `Core::save` with the reducer's `Quiet`, given only at a quiet turn, and restored by `Reducer::restore`; what in them is not plain data, the drop tokens, the shared references with what Core holds of each run, the idle waiters' replies, a press, a kept fact's stamp and the holder of a control, is saved by `machinery/saved.rs`. A press, an `AsOf` and its `Generation` have no serde of their own; their one saver and maker is the crate's `Held`, which refuses outside a save's or a restore's scope, and a `CoreRef` is restored only from the protocol's `RestoredObjects`. The makers that remain are the machinery's, `Pressed::fixture` for a test or a replay, and a record that holds them, as `On`, read back from text, which refuses outside a restore's scope.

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
        clippy::unwrap_used,
        clippy::wildcard_enum_match_arm
    )
)]

pub mod control_behaviours;
mod core;
pub mod features;
mod machinery;
#[cfg(any(test, feature = "sim"))]
pub mod sim;
#[cfg(test)]
mod tests;

pub use core::{Core, NotSend};
pub use features::announcement::{Change, Rewrite};
#[cfg(any(test, feature = "sim"))]
pub use features::probe;
#[cfg(any(test, feature = "sim"))]
pub use machinery::commands_and_events::caret::pass_batch;
pub use machinery::commands_and_events::caret::{
    CaretAt, CaretStart, Silent, Waited, has_caret_moved, read_caret,
};
pub use machinery::commands_and_events::commands::{self, Emulated, Pressed};
pub use machinery::commands_and_events::event::{Event, EventElement, EventMsaa, EventObject};
pub use machinery::commands_and_events::event_data::{
    Carried, ChangeOf, Changing, DescriptionChange, Entered, Gained, Made, NameChange, On,
    Runnable, StateChange, ValueChange, bare::*, carrying::*,
};
pub use machinery::commands_and_events::event_names::ChangedProperty;
pub use machinery::commands_and_events::events::{
    Because, Cause, Ended, HandedOn, HandedTo, Handler, HookId, OnCancel, Outcome, Refocused,
    Ruling, Start, Verdict,
};
pub use machinery::commands_and_events::job_kinds::Teller;
pub use machinery::commands_and_events::keys::{
    Goes, KeySpeech, KeyState, Press, UnsentKeys, hooked,
};
pub use machinery::commands_and_events::msaa_events::{Drain, MayFlush};
pub use machinery::commands_and_events::speech::{Marked, Span, Speech};
pub use machinery::control::{ControlRef, KeptNode, NodePlan};
pub use machinery::cx::{Cx, Readable, Unkept, UnkeptFocus};
pub use machinery::dump::DumpAnswer;
pub use machinery::focus::{AncestorNode, Focus, FocusHandle, FocusNode, FocusView};
pub use machinery::jobs::failure::{GaveUp, KeyEffect, NeverSent, OrEmpty, WorkFailed, WorkLeft};
pub use machinery::jobs::queue::{Entry, WaitPoint};
pub use machinery::jobs::tickets::{Ticket, Wake};
pub use machinery::jobs::work::{
    Acceptance, Asked, Blocking, ClipboardText, FocusWindow, FocusWindowRead, Held, HeldDone,
    HeldWork, LocalWork, ReadClipboard, StartWindow, WindowRead, Work, WorkAnswer, WorkAnswered,
    WorkDone,
};
pub use machinery::navigator::Review;
#[cfg(any(test, feature = "sim"))]
pub use machinery::processes::links::AppOutpost;
pub use machinery::processes::links::{
    ChildKind, Integrity, LaunchTicket, Open, Peer, Serving, ToChild,
};
#[cfg(test)]
pub use machinery::processes::question_subject::Thing;
pub use machinery::processes::windows_in_use::InUse;
pub use machinery::reducer::harness::{
    Answer, Answered, ControlInput, ForClient, HarnessNumber, Idleness, Reply,
};
pub use machinery::reducer::started::Started;
pub use machinery::reducer::status::Status;
pub use machinery::reducer::{
    ActTicket, Busy, Decision, Defect, Dump, Effect, Exit, Input, Leaving, NotKept, NotQuiet,
    PlanFault, Posted, Quiet, Reducer, ReducerStart, Restored, Save, Saying, Sending, Severity,
    ShellAct, Sounded, Spent, Stepped, Tell, Ticketed, ToAudio, Unopened, WatchEnd,
};
pub use machinery::saved::{AnswerSink, RestoredStray, Restoring, Saved, Unrestorable, Unsaved};
pub use machinery::settings_apps_and_rules::rules::reload::{
    ModulesTicket, NotReloaded, ReloadAnswer, ReloadOf, RulesReloaded,
};
pub use machinery::settings_apps_and_rules::rules::{BuiltInModules, GoodModule, ReadModule};
pub use machinery::settings_apps_and_rules::settings;
pub use machinery::text::{HeldRange, TextPos};
