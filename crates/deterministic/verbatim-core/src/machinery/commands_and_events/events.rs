//! Handling an event: one list of entries for each kind, run top to bottom
//! inside the event's job, each answering a [`Verdict`]
//! (ADR 0007, "The rewrite", "How the source is organized"; the lists are in
//! `features/events.rs`). A handler that must have another event handled
//! runs it itself, with [`Cx::run_control_handlers`], [`Cx::run_event`] or
//! [`Cx::focus_now`], as NVDA's handlers call it.

mod raised;

use std::pin::Pin;

use verbatim_model::objects::EventIds;
use verbatim_protocol::peer::{FollowedEvent, NodeRef};

use super::commands::AncestryNode;
use super::event::{Event, EventObject, Said};
use super::event_data::{
    self, Carried, DescriptionChange, NameChange, On, RunKind, Runnable, StateChange, ValueChange,
    kept_behaviours,
};
use super::event_names::{ChangedProperty, Named};
use crate::control_behaviours::behaviours::{Is, Judged};
use crate::core::Core;
use crate::features;
use crate::features::announcement::Rewrite;
use crate::machinery::cx::Cx;
use crate::machinery::focus::rule_rounds::{Left, OfChange, refused_change};
use crate::machinery::focus::{Committed, WhichFocus};
use crate::machinery::jobs::failure::GaveUp;
use crate::machinery::jobs::queue::{Entry as Queued, Running};
use crate::machinery::reducer::started::About;
use crate::machinery::reducer::{Decision, Defect, Dropped, PlanFault};

use raised::RaisedOn;

/// The deepest that run events nest: a deeper one can only be a loop.
const MOST_NESTED: u8 = 4;

/// One entry of a list: hooks or a handler.
pub struct Entry<E: 'static> {
    who: Who,
    run: Run<E>,
    name: &'static str,
}

/// Whose an entry is, which says whether a direct call runs it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Who {
    /// The program's, the extensions' or the document's, which only an event
    /// run from the top reaches.
    Program,
    /// The control's or the default's: what NVDA's direct call
    /// `obj.event_x()` runs. A behaviour's runs only on a control that has
    /// it.
    Control(Option<Is>),
}

/// What an entry does.
enum Run<E: 'static> {
    /// Calls each hook that matches it.
    Hooks(Hooks<E>),
    /// Runs a handler.
    Handler(Handler<E>),
}

/// A handler, its future boxed by `entry!`.
pub type Handler<E> = for<'a> fn(&'a mut Cx, &'a On, &'a E) -> Ruling<'a>;

/// A handler's future.
pub type Ruling<'a> = Pin<Box<dyn Future<Output = Result<Verdict, Ended>> + 'a>>;

/// The answers of the hooks that match an event, in the order they run.
type Hooks<E> = fn(&Core, &On, &E) -> Vec<(HookId, Hooked)>;

impl<E: Carried> Entry<E> {
    /// The hooks that match the event, global modules first, then the
    /// program's, the highest layer first in each.
    const HOOKS: Self = Self {
        who: Who::Program,
        run: Run::Hooks(no_hooks::<E>),
        name: "hooks",
    };

    /// The handler `run`, named `name`, which `entry!` makes.
    pub(crate) const fn handler(name: &'static str, who: Who, run: Handler<E>) -> Self {
        Self {
            who,
            run: Run::Handler(run),
            name,
        }
    }

    /// Hooks that answer as `hooks` says, for a test of the runner.
    #[cfg(test)]
    pub(crate) const fn hooks_from(hooks: Hooks<E>) -> Self {
        Self {
            who: Who::Program,
            run: Run::Hooks(hooks),
            name: "hooks",
        }
    }
}

/// No extension host runs yet.
// TODO(port): the hosts' hooks, each a call that waits.
const fn no_hooks<E>(_core: &Core, _on: &On, _event: &E) -> Vec<(HookId, Hooked)> {
    Vec::new()
}

/// Places a handler in a list, boxing its future: `entry!(f)` for the
/// default's or another that every control runs, `entry!(B => f)` for
/// behaviour `B`'s, which runs only on a control with `B`, and
/// `entry!(document: f)` for the document's, which [`Cx::run_control_handlers`]
/// skips as NVDA's direct call skips the tree interceptor.
macro_rules! entry {
    (document: $handler:path) => {
        $crate::machinery::commands_and_events::events::Entry::handler(
            stringify!($handler),
            $crate::machinery::commands_and_events::events::Who::Program,
            |cx, on, event| Box::pin($handler(cx, on, event)),
        )
    };
    ($is:ident => $handler:path) => {
        $crate::machinery::commands_and_events::events::Entry::handler(
            stringify!($handler),
            $crate::machinery::commands_and_events::events::Who::Control(Some(
                $crate::control_behaviours::behaviours::Is::$is,
            )),
            |cx, on, event| Box::pin($handler(cx, on, event)),
        )
    };
    ($handler:path) => {
        $crate::machinery::commands_and_events::events::Entry::handler(
            stringify!($handler),
            $crate::machinery::commands_and_events::events::Who::Control(None),
            |cx, on, event| Box::pin($handler(cx, on, event)),
        )
    };
}

pub(crate) use entry;

/// An entry's answer.
#[must_use]
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Verdict {
    /// The next entry runs.
    Pass,
    /// The event ends here.
    Stop(Because),
}

impl Verdict {
    /// Ends the event, for `why`.
    pub fn stop(why: impl Into<Because>) -> Self {
        Self::Stop(why.into())
    }
}

/// Why an entry stopped an event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Because {
    /// A hook dropped it, in the extension's own words.
    Hook {
        /// The hook.
        hook: HookId,
        /// Its words.
        words: String,
    },
    /// A hook was cancelled by one of its declared causes, and its
    /// registration's `on-cancel` is `drop`.
    HookCancelled {
        /// The hook.
        hook: HookId,
        /// What cancelled it.
        cause: Cause,
    },
    /// A behaviour's handler replaces those after it, as an NVDA overlay's
    /// handler that does not call `super()` (Claude, 2026-12-06).
    Overridden(Is),
    /// The test probe's reason.
    #[cfg(any(test, feature = "sim"))]
    Probe(features::probe::Why),
}

/// How a handler's job ends early.
#[derive(Debug, PartialEq, Eq)]
pub enum Ended {
    /// A call failed.
    GaveUp(GaveUp),
    /// [`Cx::focus_now`] committed another focus.
    Refocused(Refocused),
}

/// A proof that [`Cx::focus_now`] committed a focus: no handler can make one.
#[derive(Debug, PartialEq, Eq)]
pub struct Refocused(Committed);

impl Refocused {
    /// That of the commit that `committed` proves.
    pub(in crate::machinery) const fn of(committed: Committed) -> Self {
        Self(committed)
    }
}

impl<E: Into<GaveUp>> From<E> for Ended {
    fn from(why: E) -> Self {
        Self::GaveUp(why.into())
    }
}

/// A registered hook, by its number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HookId(u32);

impl HookId {
    /// The hook numbered `number`.
    #[must_use]
    pub const fn new(number: u32) -> Self {
        Self(number)
    }
}

/// What a hook's call came to.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "only the extension host, not built yet, and the tests make it"
    )
)]
#[derive(Debug)]
pub(crate) enum Hooked {
    /// Its answer.
    Answered(HookAnswer),
    /// It was cancelled by `cause`, and its registration answers `on_cancel`.
    Cancelled {
        /// What cancelled it.
        cause: Cause,
        /// Its registration's cancelled outcome.
        on_cancel: OnCancel,
    },
}

/// What cancels a holding hook.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Cause {
    /// A key pressed after the event.
    LaterKey,
    /// A focus waiting.
    PendingFocus,
    /// A focus committed.
    Committed,
}

/// A registration's cancelled outcome.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OnCancel {
    /// The default announcement goes on.
    Pass,
    /// Nothing is said for the event.
    Drop,
}

/// A hook's answer, as the extension interface gives it.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "only the extension host, not built yet, and the tests make it"
    )
)]
#[derive(Debug)]
pub(crate) enum HookAnswer {
    /// The next entry runs.
    Pass,
    /// The event ends, for these words.
    Drop(String),
    /// These properties change, for this announcement only.
    Rewrite(Rewrite),
    /// Core runs these events, in order, then answers `then`.
    HandOn {
        /// The events.
        events: Vec<HandedOn>,
        /// Where each starts.
        start: Start,
        /// The answer after them.
        then: Then,
    },
    /// Core commits this node as the focus now, which ends the job.
    #[cfg_attr(
        test,
        expect(dead_code, reason = "only the extension host, not built yet, makes it")
    )]
    HandOnFocus(NodeRef),
}

/// An event a hook hands on: its kind and control.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HandedOn {
    kind: ChangedProperty,
    to: HandedTo,
}

impl HandedOn {
    /// The event of `kind` on `to`.
    #[must_use]
    pub const fn new(kind: ChangedProperty, to: HandedTo) -> Self {
        Self { kind, to }
    }
}

/// The control of an event a hook hands on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandedTo {
    /// The hook's own event's.
    This,
    /// The committed focus.
    Focus,
}

/// A hook's answer after the events it handed on.
#[cfg_attr(
    not(test),
    expect(
        dead_code,
        reason = "only the extension host, not built yet, and the tests make it"
    )
)]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Then {
    /// The next entry runs.
    Pass,
    /// The event ends, for these words.
    Drop(String),
}

/// Where a list starts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Start {
    /// At its top: NVDA's `executeEvent`.
    Top,
    /// At the control's handlers, skipping hooks and the document:
    /// NVDA's direct call `obj.event_x()`.
    Control,
}

/// An event that is read as it runs.
#[derive(Clone, Copy)]
enum Nested<'a> {
    /// Core made it, about this control, and it starts there.
    Made(&'a On, Start),
    /// A reader told it, so it starts at its top.
    Told(&'a Event<On>),
}

/// What an entry came to, as the log has it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Its verdict.
    Verdict(Verdict),
    /// It gave up.
    GaveUp(GaveUp),
    /// A focus it executed was committed.
    Refocused,
}

/// The events a job runs: how deeply they nest, the number of the last, and
/// the one whose entries run. The job's own value, in its context.
#[derive(Debug, Default)]
pub(crate) struct Nesting {
    depth: u8,
    last: u32,
    running: Option<u32>,
}

impl Nesting {
    /// The next event's number in the job.
    pub(in crate::machinery) const fn number(&mut self) -> u32 {
        self.last = self.last.saturating_add(1);
        self.last
    }
}

impl Cx {
    /// Runs the control handlers of the event of kind `E` about `on`, whose
    /// data Core makes now: NVDA's direct call `obj.event_x()`, which skips
    /// hooks and the document.
    ///
    /// # Errors
    ///
    /// A failure inside it, as a direct call's exception reaches its caller,
    /// and a committed [`Cx::focus_now`]. Its own `Stop` ends only it.
    pub async fn run_control_handlers<E: Runnable>(&mut self, on: &On) -> Result<(), Ended> {
        let inside = self.descend()?;
        self.nested::<E>(Nested::Made(on, Start::Control), inside)
            .await
    }

    /// Runs the event of kind `E` about `on` from the top of its list, hooks
    /// included, with data Core makes now: NVDA's `executeEvent`.
    ///
    /// # Errors
    ///
    /// A [`GaveUp`] for nesting too deep when it would nest past the
    /// deepest, which it refuses, and a committed [`Cx::focus_now`]. A failure inside it ends
    /// only it, as `executeEvent` catches its event's exception
    /// (`eventHandler.py` 357 to 359).
    pub async fn run_event<E: Runnable>(&mut self, on: &On) -> Result<(), Ended> {
        let inside = self.descend()?;
        match self.nested::<E>(Nested::Made(on, Start::Top), inside).await {
            Err(Ended::GaveUp(_)) => Ok(()),
            ran => ran,
        }
    }

    /// The committed focus, as a control an event can be about; `None` before
    /// any is committed.
    #[must_use]
    pub fn focus(&self) -> Option<On> {
        self.with(false, |shared| shared.core.focus().handle().map(On::Focus))
    }

    /// Goes one level deeper for a nested event, giving the event it is
    /// inside; past the deepest, the logged defect that refuses the call.
    pub(in crate::machinery) fn descend(&mut self) -> Result<Option<u32>, Ended> {
        if self.nesting.depth == MOST_NESTED {
            self.log(Decision::Defect(Defect::TooDeep));
            return Err(GaveUp::TOO_DEEP.into());
        }
        self.nesting.depth = self.nesting.depth.saturating_add(1);
        Ok(self.nesting.running)
    }

    /// Runs an event nested in the one running, one level deeper already,
    /// inside the event `inside`. A change ends once it is read if a rule refuses it,
    /// and nothing of its list runs, as an NVDA overlay's handler takes the place of the
    /// default's however it is called.
    async fn nested<E: Runnable>(
        &mut self,
        nested: Nested<'_>,
        inside: Option<u32>,
    ) -> Result<(), Ended> {
        let (on, start) = match nested {
            Nested::Made(on, start) => (on, start),
            Nested::Told(event) => (event.object(), Start::Top),
        };
        let event = self.nesting.number();
        self.log(Decision::Runs {
            event,
            inside,
            kind: E::KIND.text(),
            on: std::mem::discriminant(on),
            start,
        });
        let ran = match E::make(self, on).await {
            Ok((behaviours, data)) => {
                let change = match (nested, E::KIND) {
                    (Nested::Told(event), _) => OfChange::told(event),
                    (Nested::Made(on, _), Named::Change(changed)) => OfChange::made(on, changed),
                    (Nested::Made(..), _) => None,
                };
                match self.refuses(change).await {
                    Ok(true) => Ok(()),
                    Ok(false) => run(self, on, data, behaviours, start, event).await,
                    Err(left) => Err(GaveUp::from(left).into()),
                }
            }
            Err(why) => {
                self.log(Decision::Unmade { event, why });
                Err(why.into())
            }
        };
        self.leave();
        ran
    }

    /// Whether a rule refuses `change`, with the line that says so, `None` being an
    /// event that no rule is judged on at its turn.
    async fn refuses(&mut self, change: Option<OfChange<'_>>) -> Result<bool, Left> {
        let Some(change) = change else {
            return Ok(false);
        };
        let Some(by) = refused_change(self, change).await? else {
            return Ok(false);
        };
        self.note(Decision::by_object(by));
        Ok(true)
    }

    /// Comes back out one level; the list that ran restored the event
    /// whose entries run.
    pub(in crate::machinery) const fn leave(&mut self) {
        self.nesting.depth = self.nesting.depth.saturating_sub(1);
    }

    /// The number of the event whose entries run.
    pub(in crate::machinery) const fn running(&self) -> Option<u32> {
        self.nesting.running
    }
}

impl Start {
    /// Runs an event of kind `E` about `on` as the call it names.
    pub(in crate::machinery) async fn run<E: Runnable>(
        self,
        cx: &mut Cx,
        on: &On,
    ) -> Result<(), Ended> {
        match self {
            Self::Top => cx.run_event::<E>(on).await,
            Self::Control => cx.run_control_handlers::<E>(on).await,
        }
    }
}

/// Runs an event of `data` about `on`, a control with `behaviours`, from
/// `start`: the one way into a list, each kind's [`Carried::LIST`], after the
/// extensions' hooks. A caret's event is on the hot path, so no hook is called for
/// it. `event` is its number in the job.
pub(in crate::machinery) fn run<'a, E: Carried>(
    cx: &'a mut Cx,
    on: &'a On,
    data: E,
    behaviours: Judged,
    start: Start,
    event: u32,
) -> Pin<Box<dyn Future<Output = Result<(), Ended>> + 'a>> {
    let on = EventControl::new(on, behaviours);
    Box::pin(async move {
        let hooks = (E::KIND != Named::Caret).then_some(Entry::HOOKS);
        let entries = hooks.iter().chain(E::LIST);
        run_list(cx, entries, &on, data, start, event).await
    })
}

/// The control an event is about, with its behaviours as the event starts:
/// a focus-ancestry entry's, kept since its commit, or any other's, chosen from
/// the values the event was made from.
#[derive(Clone, Copy)]
pub(crate) struct EventControl<'a> {
    on: &'a On,
    behaviours: Judged,
}

impl<'a> EventControl<'a> {
    /// The control `on` names, with `behaviours`.
    pub(crate) const fn new(on: &'a On, behaviours: Judged) -> Self {
        Self { on, behaviours }
    }
}

/// Runs one list, from its top or from the control's handlers, logging each
/// entry it runs and skipping a behaviour's that the control lacks.
pub(crate) async fn run_list<E: Carried>(
    cx: &mut Cx,
    list: impl IntoIterator<Item = &Entry<E>>,
    control: &EventControl<'_>,
    mut data: E,
    start: Start,
    event: u32,
) -> Result<(), Ended> {
    let EventControl { on, behaviours } = *control;
    let outer = cx.nesting.running;
    let ran = async {
        for entry in list {
            let runs = match entry.who {
                Who::Program => start == Start::Top,
                Who::Control(None) => true,
                // A behaviour's entry needs its behaviours known.
                Who::Control(Some(is)) => behaviours.known().is_some_and(|known| known.has(is)),
            };
            if !runs {
                continue;
            }
            cx.nesting.running = Some(event);
            let outcome = match entry.run {
                Run::Hooks(hooks) => {
                    let answers = cx.with(false, |shared| hooks(&shared.core, on, &data));
                    call_hooks(cx, on, &mut data, answers).await
                }
                Run::Handler(handler) => handler(cx, on, &data).await,
            };
            let logged = match &outcome {
                Ok(verdict) => Outcome::Verdict(verdict.clone()),
                Err(Ended::GaveUp(why)) => {
                    if let Some(no_place) = why.no_place() {
                        let fault = PlanFault::no_place(no_place);
                        cx.log(Decision::Defect(Defect::Plan(fault)));
                    }
                    Outcome::GaveUp(*why)
                }
                Err(Ended::Refocused(_)) => Outcome::Refocused,
            };
            cx.log(Decision::Entry {
                event,
                entry: entry.name,
                outcome: logged,
            });
            match outcome? {
                Verdict::Pass => {}
                Verdict::Stop(_) => return Ok(()),
            }
        }
        Ok(())
    };
    let ran = ran.await;
    cx.nesting.running = outer;
    ran
}

/// Applies the hooks' answers in turn: the extension interface's verdicts as
/// the runner's.
async fn call_hooks<E: Carried>(
    cx: &mut Cx,
    on: &On,
    data: &mut E,
    answers: Vec<(HookId, Hooked)>,
) -> Result<Verdict, Ended> {
    for (hook, hooked) in answers {
        let answer = match hooked {
            Hooked::Answered(answer) => answer,
            Hooked::Cancelled {
                on_cancel: OnCancel::Pass,
                ..
            } => continue,
            Hooked::Cancelled {
                cause,
                on_cancel: OnCancel::Drop,
            } => return Ok(Verdict::Stop(Because::HookCancelled { hook, cause })),
        };
        match answer {
            HookAnswer::Pass => {}
            HookAnswer::Drop(words) => return Ok(Verdict::Stop(Because::Hook { hook, words })),
            HookAnswer::Rewrite(rewrite) => {
                if let Some(presented) = data.presented_mut() {
                    presented.rewrite(rewrite);
                    data.judge_by(event_data::reported(cx, on));
                }
            }
            HookAnswer::HandOn {
                events,
                start,
                then,
            } => {
                for handed in events {
                    hand_on(cx, on, handed, start).await?;
                }
                if let Then::Drop(words) = then {
                    return Ok(Verdict::Stop(Because::Hook { hook, words }));
                }
            }
            HookAnswer::HandOnFocus(node) => match cx.focus_now(node).await? {},
        }
    }
    Ok(Verdict::Pass)
}

/// Runs an event a hook handed on, as the call its `start` names.
async fn hand_on(cx: &mut Cx, on: &On, handed: HandedOn, start: Start) -> Result<(), Ended> {
    let focus;
    let to = match handed.to {
        HandedTo::This => on,
        HandedTo::Focus => match cx.focus() {
            Some(found) => {
                focus = found;
                &focus
            }
            None => return Ok(()),
        },
    };
    handed.kind.run(cx, to, start).await
}

/// The job of an event: one a reader told, about its control or about the
/// committed focus at its turn, or one a job queued.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct Job(EventJob);

/// What a job handles.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
enum EventJob {
    On(Box<Event<On>>),
    Focus(Box<Event<()>>, WhichFocus),
    /// One [`Cx::raise`] queued: its kind and its object, whose data is read at
    /// its turn.
    Raised(RunKind, RaisedOn),
}

impl Job {
    pub(in crate::machinery) fn new(event: Event<On>) -> Self {
        Self(EventJob::On(Box::new(event)))
    }

    /// An MSAA caret event the drain sends to the last queued focus, as
    /// NVDA's `processGenericWinEvent` queues `caret` on it
    /// (`IAccessibleHandler/__init__.py` 634 to 667): at its turn every
    /// focus queued before it has been committed or refused, and it runs on
    /// the committed focus if that is the control it was sent to
    /// ([`FocusView::is_control`](crate::machinery::focus::FocusView::is_control)), as NVDA's caret
    /// handlers act only on the focus object.
    pub(in crate::machinery) fn on_focus(event: Event<()>, to: WhichFocus) -> Self {
        Self(EventJob::Focus(Box::new(event), to))
    }
}

impl From<Job> for features::Job {
    fn from(job: Job) -> Self {
        Self::Event(job)
    }
}

impl Queued for Job {
    fn name(&self) -> &'static str {
        match &self.0 {
            EventJob::On(event) => event.kind().entry().name,
            EventJob::Focus(event, _) => event.kind().entry().name,
            EventJob::Raised(kind, _) => kind.named().text(),
        }
    }

    fn about(&self) -> About {
        match &self.0 {
            EventJob::On(event) => About::event(event),
            EventJob::Focus(event, _) => About::event(event),
            // No reader told it, and it finds its object again at its turn.
            EventJob::Raised(..) => About::NOTHING,
        }
    }

    fn run(self, cx: Cx) -> Running {
        match self.0 {
            EventJob::On(event) => {
                let event = on_ancestry(&cx, *event);
                Box::pin(told(cx, event))
            }
            EventJob::Focus(event, to) => {
                let focus = |core: &crate::core::Core, to: &WhichFocus| {
                    let focus = core.focus();
                    focus.handle().filter(|_| focus.is_control(to))
                };
                let Some(focus) = cx.read_for(focus, to) else {
                    cx.note(Decision::Dropped(Dropped::NotFocus));
                    return Box::pin(async { Ok(()) });
                };
                Box::pin(told(cx, event.map(|()| On::Focus(focus))))
            }
            EventJob::Raised(kind, on) => Box::pin(raised::raised(cx, kind, on)),
        }
    }
}

/// `event`, about the focus or the ancestor of it that the ids of its MSAA
/// object name ([`FocusView::named_by`](crate::machinery::focus::FocusView::named_by)), if a
/// handler acts on its kind there. The drain made an object of the ids, as
/// `winEventToNVDAEvent` does, where NVDA finds the object it holds already
/// (`IAccessibleHandler/__init__.py` 583 to 594, 681 to 691).
fn on_ancestry(cx: &Cx, event: Event<On>) -> Event<On> {
    let On::Element(EventObject::Msaa(object)) = event.object() else {
        return event;
    };
    let of_states = matches!(
        event.named(),
        Named::Change(ChangedProperty::States)
            | Named::Selection
            | Named::SelectionAdd
            | Named::SelectionRemove
            | Named::SelectionWithin
    );
    // NVDA says these of the focus alone (1403 to 1419).
    let focus_alone = matches!(
        event.named(),
        Named::Change(
            ChangedProperty::Name | ChangedProperty::Value | ChangedProperty::Description
        )
    );
    if !of_states && !focus_alone {
        return event;
    }
    let ids = object.ids().event_ids();
    let named = |core: &Core, ids: &EventIds| core.focus().named_by(*ids);
    match cx.read_for(named, ids) {
        Some(AncestryNode::Ancestor(_)) if focus_alone => event,
        // Its text changed, and nothing of it is said.
        Some(_)
            if event.named() == Named::Change(ChangedProperty::Value)
                && cx.read(|core| {
                    core.focus()
                        .focused()
                        .is_some_and(|focus| focus.composed().has(Is::UnportedText))
                }) =>
        {
            event
        }
        Some(node) => event.map(|_| On::from(node)),
        None => event,
    }
}

/// How Core takes a change of a control of the focus ancestry.
enum Taken {
    /// One whose property is read now, as NVDA reads it when it handles the event,
    /// whichever API told it: a UI Automation property's change names the property
    /// alone, and NVDA uses the value that arrives with it for nothing
    /// (`UIAHandler/__init__.py` 973).
    Read(ChangedProperty),
    /// One of an edit field's value, which its handler takes as a change of the text
    /// and does not read (`editable_text::value_change`).
    AsText,
}

/// How Core takes the change that `event` tells of a control of the focus ancestry,
/// `None` for any other event.
fn read_now(cx: &Cx, event: &Event<On>) -> Option<Taken> {
    let (Said::Win(_) | Said::UiaFollowed(FollowedEvent::PropertyChanged(_))) = event.said() else {
        return None;
    };
    let Named::Change(changed) = event.named() else {
        return None;
    };
    let kept = kept_behaviours(cx, Some(event.object().ancestry_entry()?))?.known()?;
    let is_text = changed == ChangedProperty::Value && kept.has(Is::EditableText);
    Some(if is_text {
        Taken::AsText
    } else {
        Taken::Read(changed)
    })
}

/// A told event: its data made at its turn, then its list from the top. A
/// failure, logged by its entry, or a committed focus ends it.
async fn told(mut cx: Cx, event: Event<On>) -> Result<(), GaveUp> {
    #[cfg(any(test, feature = "sim"))]
    features::probe::took(&mut cx, &event);
    match read_now(&cx, &event) {
        Some(Taken::Read(changed)) => {
            return match changed {
                ChangedProperty::States => changed_as::<StateChange>(&mut cx, &event).await,
                ChangedProperty::Name => changed_as::<NameChange>(&mut cx, &event).await,
                ChangedProperty::Value => changed_as::<ValueChange>(&mut cx, &event).await,
                ChangedProperty::Description => {
                    changed_as::<DescriptionChange>(&mut cx, &event).await
                }
            };
        }
        Some(Taken::AsText) if cx.refuses(OfChange::told(&event)).await? => return Ok(()),
        Some(Taken::AsText) | None => {}
    }
    match event_data::told(&mut cx, &event).await {
        Ok(()) | Err(Ended::GaveUp(_) | Ended::Refocused(_)) => Ok(()),
    }
}

/// Runs the change `event` tells from the top of its list, its data read now, unless
/// a rule refuses it.
async fn changed_as<E: Runnable>(cx: &mut Cx, event: &Event<On>) -> Result<(), GaveUp> {
    let ran = match cx.descend() {
        Ok(inside) => cx.nested::<E>(Nested::Told(event), inside).await,
        Err(why) => Err(why),
    };
    match ran {
        Ok(()) | Err(Ended::GaveUp(_) | Ended::Refocused(_)) => Ok(()),
    }
}

// So a waiting event job holds no `Cx`; [`Carried`] asks it of what a handler is
// lent.
const _: () = {
    const fn sent<T: Send>() {}
    sent::<Job>();
};
