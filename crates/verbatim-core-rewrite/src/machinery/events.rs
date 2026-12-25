//! Handling an event: one list of entries for each kind, run top to bottom
//! inside the event's job, each answering a [`Verdict`]
//! (ADR 0007, "The rewrite", "How the source is organized"; the lists are in
//! `features/events.rs`). A handler that must have another event handled
//! runs it itself, with [`Cx::run_control_handlers`], [`Cx::run_event`] or
//! [`Cx::focus_now`], as NVDA's handlers call it.

mod raised;

use std::pin::Pin;

use verbatim_model::objects::EventIds;
use verbatim_protocol::peer::{EventKind, NodeRef, UiaEvent};

use super::commands::AncestryNode;
use super::cx::Cx;
use super::event::{Event, EventObject, Said};
use super::failure::GaveUp;
use super::named::Named;
use super::queue::last_focus::SentTo;
use super::queue::{Entry as Queued, Running};
use super::reducer::{Decision, Defect, Dropped, PlanFault};
use super::started::StartedPlace;
use super::what::{
    self, Carried, DescriptionChange, NameChange, On, RunKind, Runnable, StateChange, ValueChange,
    What, kept_behaviours,
};
use crate::core::Core;
use crate::features::announcement::Rewrite;
use crate::features::{self, events as lists};
use crate::objects::behaviours::{Is, Judged};

use raised::RaisedOn;

/// The deepest that run events nest: a deeper one can only be a loop.
const MOST_NESTED: u8 = 4;

/// One entry of a list: rules, hooks, or a handler.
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
    /// Applies the rules that judge this event.
    Rules(Judge<E>),
    /// Calls each hook that matches it.
    Hooks(Hooks<E>),
    /// Runs a handler.
    Handler(Handler<E>),
}

/// A handler, its future boxed by `entry!`.
pub type Handler<E> = for<'a> fn(&'a mut Cx, &'a On, &'a E) -> Ruling<'a>;

/// A handler's future.
pub type Ruling<'a> = Pin<Box<dyn Future<Output = Result<Verdict, Ended>> + 'a>>;

/// The rule of the loaded modules that drops an event, if one does.
type Judge<E> = fn(&Core, &On, &E) -> Option<RuleId>;

/// The answers of the hooks that match an event, in the order they run.
type Hooks<E> = fn(&Core, &On, &E) -> Vec<(HookId, Hooked)>;

impl<E: Carried> Entry<E> {
    /// The rules that judge the event: `drop`, in the focus job also
    /// `veto-focus` and `redirect-focus`.
    pub const RULES: Self = Self {
        who: Who::Program,
        run: Run::Rules(no_rules::<E>),
        name: "rules",
    };

    /// The hooks that match the event, global modules first, then the
    /// program's, the highest layer first in each.
    pub const HOOKS: Self = Self {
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

    /// Rules judged by `judge`, for a test of the runner.
    #[cfg(test)]
    pub(crate) const fn rules_from(judge: Judge<E>) -> Self {
        Self {
            who: Who::Program,
            run: Run::Rules(judge),
            name: "rules",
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

/// No module's rules are loaded yet.
// TODO(port): the modules' `drop` rules, applied lowest layer first.
const fn no_rules<E>(_core: &Core, _on: &On, _event: &E) -> Option<RuleId> {
    None
}

/// No extension host runs yet.
// TODO(port): the hosts' hooks, each a call that waits.
const fn no_hooks<E>(_core: &Core, _on: &On, _event: &E) -> Vec<(HookId, Hooked)> {
    Vec::new()
}

/// Places a handler in a list, boxing its future: `entry!(f)` for the
/// default's or another that every control runs, `entry!(B => f)` for
/// behaviour `B`'s, which runs only on a control with `B`, and
/// `entry!(document: f)` for the document's and `entry!(program: f)` for a
/// program's built-in module's, which [`Cx::run_control_handlers`] skips as
/// NVDA's direct call skips the tree interceptor and the app module.
macro_rules! entry {
    (program: $handler:path) => {
        $crate::machinery::events::Entry::handler(
            stringify!($handler),
            $crate::machinery::events::Who::Program,
            |cx, on, event| Box::pin($handler(cx, on, event)),
        )
    };
    (document: $handler:path) => {
        $crate::machinery::events::Entry::handler(
            stringify!($handler),
            $crate::machinery::events::Who::Program,
            |cx, on, event| Box::pin($handler(cx, on, event)),
        )
    };
    ($is:ident => $handler:path) => {
        $crate::machinery::events::Entry::handler(
            stringify!($handler),
            $crate::machinery::events::Who::Control(Some($crate::objects::behaviours::Is::$is)),
            |cx, on, event| Box::pin($handler(cx, on, event)),
        )
    };
    ($handler:path) => {
        $crate::machinery::events::Entry::handler(
            stringify!($handler),
            $crate::machinery::events::Who::Control(None),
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
    /// A module's rule dropped it.
    Rule(RuleId),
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
    /// Verbatim's own program's built-in module dropped it
    /// (`features/own_program.rs`).
    OwnProgram,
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
pub struct Refocused(());

impl Refocused {
    pub(in crate::machinery) const fn new() -> Self {
        Self(())
    }
}

impl<E: Into<GaveUp>> From<E> for Ended {
    fn from(why: E) -> Self {
        Self::GaveUp(why.into())
    }
}

/// A rule of a loaded module, by its number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RuleId(u32);

impl RuleId {
    /// The rule numbered `number`.
    #[must_use]
    pub const fn new(number: u32) -> Self {
        Self(number)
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
    kind: HandedKind,
    to: HandedTo,
}

impl HandedOn {
    /// The event of `kind` on `to`.
    #[must_use]
    pub const fn new(kind: HandedKind, to: HandedTo) -> Self {
        Self { kind, to }
    }
}

/// The kinds a hook may hand on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HandedKind {
    /// A state change.
    StateChange,
    /// A name change.
    NameChange,
    /// A value change.
    ValueChange,
    /// A description change.
    DescriptionChange,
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
    /// At the control's handlers, skipping rules, hooks and the document:
    /// NVDA's direct call `obj.event_x()`.
    Control,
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
    /// rules, hooks and the document.
    ///
    /// # Errors
    ///
    /// A failure inside it, as a direct call's exception reaches its caller,
    /// and a committed [`Cx::focus_now`]. Its own `Stop` ends only it.
    pub async fn run_control_handlers<E: Runnable>(&mut self, on: &On) -> Result<(), Ended> {
        let inside = self.descend()?;
        self.nested::<E>(on, Start::Control, inside).await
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
        match self.nested::<E>(on, Start::Top, inside).await {
            Err(Ended::GaveUp(_)) => Ok(()),
            ran => ran,
        }
    }

    /// The committed focus, as a control an event can be about; `None` before
    /// any is committed.
    #[must_use]
    pub fn focus(&self) -> Option<On> {
        self.with(false, |shared| shared.core.focus.handle().map(On::Focus))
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
    /// inside the event `inside`.
    async fn nested<E: Runnable>(
        &mut self,
        on: &On,
        start: Start,
        inside: Option<u32>,
    ) -> Result<(), Ended> {
        let event = self.nesting.number();
        self.log(Decision::Runs {
            event,
            inside,
            kind: E::KIND.text(),
            on: std::mem::discriminant(on),
            start,
        });
        let ran = match E::make(self, on).await {
            Ok((behaviours, data)) => run(self, on, data.into(), behaviours, start, event).await,
            Err(why) => {
                self.log(Decision::Unmade { event, why });
                Err(why.into())
            }
        };
        self.leave();
        ran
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

/// Runs `what` about `on`, a control with `behaviours`, from `start`: the
/// one way into a list, each kind finding its own by an exhaustive match.
/// `event` is its number in the job.
pub(in crate::machinery) fn run<'a>(
    cx: &'a mut Cx,
    on: &'a On,
    what: What,
    behaviours: Judged,
    start: Start,
    event: u32,
) -> Pin<Box<dyn Future<Output = Result<(), Ended>> + 'a>> {
    let on = Control::new(on, behaviours);
    Box::pin(async move {
        match what {
            What::GainFocus(data) => run_list(cx, lists::GAIN_FOCUS, &on, data, start, event).await,
            What::FocusEntered(data) => {
                run_list(cx, lists::FOCUS_ENTERED, &on, data, start, event).await
            }
            What::StateChange(data) => {
                run_list(cx, lists::STATE_CHANGE, &on, data, start, event).await
            }
            What::NameChange(data) => {
                run_list(cx, lists::NAME_CHANGE, &on, data, start, event).await
            }
            What::ValueChange(data) => {
                run_list(cx, lists::VALUE_CHANGE, &on, data, start, event).await
            }
            What::DescriptionChange(data) => {
                run_list(cx, lists::DESCRIPTION_CHANGE, &on, data, start, event).await
            }
            What::Alert(data) => run_list(cx, lists::ALERT, &on, data, start, event).await,
            What::Selection(data) => run_list(cx, lists::SELECTION, &on, data, start, event).await,
            What::SelectionAdd(data) => {
                run_list(cx, lists::SELECTION_ADD, &on, data, start, event).await
            }
            What::SelectionRemove(data) => {
                run_list(cx, lists::SELECTION_REMOVE, &on, data, start, event).await
            }
            What::SelectionWithin(data) => {
                run_list(cx, lists::SELECTION_WITHIN, &on, data, start, event).await
            }
            What::Show(data) => run_list(cx, lists::SHOW, &on, data, start, event).await,
            What::Hide(data) => run_list(cx, lists::HIDE, &on, data, start, event).await,
            What::Caret(data) => run_list(cx, lists::CARET, &on, data, start, event).await,
            What::TextChange(data) => {
                run_list(cx, lists::TEXT_CHANGE, &on, data, start, event).await
            }
            What::ElementSelected(data) => {
                run_list(cx, lists::ELEMENT_SELECTED, &on, data, start, event).await
            }
            What::WindowOpened(data) => {
                run_list(cx, lists::WINDOW_OPENED, &on, data, start, event).await
            }
            What::Notification(data) => {
                run_list(cx, lists::NOTIFICATION, &on, data, start, event).await
            }
        }
    })
}

/// The control an event is about, with its behaviours as the event starts:
/// a focus-ancestry entry's, kept since its commit, or any other's, chosen from
/// the values the event was made from.
#[derive(Clone, Copy)]
pub(crate) struct Control<'a> {
    on: &'a On,
    behaviours: Judged,
}

impl<'a> Control<'a> {
    /// The control `on` names, with `behaviours`.
    pub(crate) const fn new(on: &'a On, behaviours: Judged) -> Self {
        Self { on, behaviours }
    }
}

/// Runs one list, from its top or from the control's handlers, logging each
/// entry it runs and skipping a behaviour's that the control lacks.
pub(crate) async fn run_list<E: Carried>(
    cx: &mut Cx,
    list: &[Entry<E>],
    control: &Control<'_>,
    mut data: E,
    start: Start,
    event: u32,
) -> Result<(), Ended> {
    let Control { on, behaviours } = *control;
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
                Run::Rules(judge) => {
                    let rule = cx.with(false, |shared| judge(&shared.core, on, &data));
                    Ok(rule.map_or(Verdict::Pass, |rule| Verdict::Stop(Because::Rule(rule))))
                }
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
                    what::reported(cx, on, |reported| data.diff(reported));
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
    match handed.kind {
        HandedKind::StateChange => run_as::<StateChange>(cx, to, start).await,
        HandedKind::NameChange => run_as::<NameChange>(cx, to, start).await,
        HandedKind::ValueChange => run_as::<ValueChange>(cx, to, start).await,
        HandedKind::DescriptionChange => run_as::<DescriptionChange>(cx, to, start).await,
    }
}

/// Runs an event of kind `E` as the call `start` names.
async fn run_as<E: Runnable>(cx: &mut Cx, on: &On, start: Start) -> Result<(), Ended> {
    match start {
        Start::Top => cx.run_event::<E>(on).await,
        Start::Control => cx.run_control_handlers::<E>(on).await,
    }
}

/// The job of an event: one a reader told, about its control or about the
/// committed focus at its turn, or one a job queued.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct Job(About);

#[derive(Debug, serde::Serialize, serde::Deserialize)]
enum About {
    On(Box<Event<On>>),
    Focus(Box<Event<()>>, SentTo),
    /// One [`Cx::raise`] queued: its kind and its object, whose data is read at
    /// its turn.
    Raised(RunKind, RaisedOn),
}

impl Job {
    pub(in crate::machinery) fn new(event: Event<On>) -> Self {
        Self(About::On(Box::new(event)))
    }

    /// An MSAA caret event the drain sends to the last queued focus, as
    /// NVDA's `processGenericWinEvent` queues `caret` on it
    /// (`IAccessibleHandler/__init__.py` 634 to 667): at its turn every
    /// focus queued before it has been committed or refused, and it runs on
    /// the committed focus if that is the control it was sent to
    /// ([`SentTo::is_focus`]), as NVDA's caret handlers act only on the focus
    /// object.
    pub(in crate::machinery) fn on_focus(event: Event<()>, to: SentTo) -> Self {
        Self(About::Focus(Box::new(event), to))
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
            About::On(event) => event.kind().entry().name,
            About::Focus(event, _) => event.kind().entry().name,
            About::Raised(kind, _) => kind.named().text(),
        }
    }

    fn about(&self) -> (Option<EventKind>, StartedPlace) {
        match &self.0 {
            About::On(event) => (Some(event.kind()), StartedPlace::of_event(event)),
            About::Focus(event, _) => (Some(event.kind()), StartedPlace::of_event(event)),
            // No reader told it.
            About::Raised(..) => (None, StartedPlace::Nowhere),
        }
    }

    fn run(self, cx: Cx) -> Running {
        match self.0 {
            About::On(event) => {
                let event = on_ancestry(&cx, *event);
                Box::pin(told(cx, event))
            }
            About::Focus(event, to) => {
                let focus = |core: &crate::core::Core, to: &SentTo| {
                    let focus = &core.focus;
                    to.is_focus(focus).then(|| focus.handle()).flatten()
                };
                let Some(focus) = cx.read_for(focus, to) else {
                    cx.note(Decision::Dropped(Dropped::NotFocus));
                    return Box::pin(async { Ok(()) });
                };
                Box::pin(told(cx, event.map(|()| On::Focus(focus))))
            }
            About::Raised(kind, on) => Box::pin(raised::raised(cx, kind, on)),
        }
    }
}

/// `event`, about the focus or the ancestor of it that the ids of its MSAA
/// object name ([`Focus::named_by`](super::focus::Focus::named_by)), if a
/// handler acts on its kind there. The drain made an object of the ids, as
/// `winEventToNVDAEvent` does, where NVDA finds the object it holds already
/// (`IAccessibleHandler/__init__.py` 583 to 594, 681 to 691).
fn on_ancestry(cx: &Cx, event: Event<On>) -> Event<On> {
    let On::Element(EventObject::Msaa(object)) = event.object() else {
        return event;
    };
    let of_states = matches!(
        event.named(),
        Named::StateChange
            | Named::Selection
            | Named::SelectionAdd
            | Named::SelectionRemove
            | Named::SelectionWithin
    );
    // NVDA says these of the focus alone (1403 to 1419).
    let focus_alone = matches!(
        event.named(),
        Named::NameChange | Named::ValueChange | Named::DescriptionChange
    );
    if !of_states && !focus_alone {
        return event;
    }
    let ids = object.ids().event_ids();
    let named = |core: &Core, ids: &EventIds| core.focus.named_by(*ids, &core.foreground);
    match cx.read_for(named, ids) {
        Some(AncestryNode::Ancestor(_)) if focus_alone => event,
        // Its text changed, and nothing of it is said.
        Some(_)
            if event.named() == Named::ValueChange
                && cx.read(|core| core.focus.is_unported_text()) =>
        {
            event
        }
        Some(node) => event.map(|_| On::from(node)),
        None => event,
    }
}

/// The change that `event` tells of a control of the focus ancestry, which is
/// read now, as NVDA reads it when it handles the event, whichever API told it:
/// a UI Automation property's change names the property alone, and NVDA uses
/// the value that arrives with it for nothing (`UIAHandler/__init__.py` 973).
/// `None` for any other event, and for a change of the value of an edit field,
/// whose handler says nothing of it (`editable_text::value_change`).
fn read_now(cx: &Cx, event: &Event<On>) -> Option<RunKind> {
    let (Said::Win(_) | Said::Uia(UiaEvent::PropertyChanged(_))) = event.said() else {
        return None;
    };
    let kept = kept_behaviours(cx, Some(event.object().ancestry_entry()?))?.known()?;
    let changed = [
        (Named::StateChange, RunKind::StateChange),
        (Named::NameChange, RunKind::NameChange),
        (Named::ValueChange, RunKind::ValueChange),
        (Named::DescriptionChange, RunKind::DescriptionChange),
    ];
    let (named, kind) = changed
        .into_iter()
        .find(|(named, _)| *named == event.named())?;
    let is_text = named == Named::ValueChange && kept.has(Is::EditableText);
    (!is_text).then_some(kind)
}

/// A told event: its data made at its turn, then its list from the top. A
/// failure, logged by its entry, or a committed focus ends it.
async fn told(mut cx: Cx, event: Event<On>) -> Result<(), GaveUp> {
    #[cfg(any(test, feature = "sim"))]
    features::probe::took(&mut cx, &event);
    if let Some(change) = read_now(&cx, &event) {
        return raised::run(&mut cx, change, event.object()).await;
    }
    let Some((behaviours, what)) = What::told(&mut cx, &event) else {
        return Ok(());
    };
    let number = cx.nesting.number();
    match run(
        &mut cx,
        event.object(),
        what,
        behaviours,
        Start::Top,
        number,
    )
    .await
    {
        Ok(()) | Err(Ended::GaveUp(_) | Ended::Refocused(_)) => Ok(()),
    }
}

// So a waiting event job, and what a handler is lent, hold no `Cx`.
const _: () = {
    const fn sent<T: Send>() {}
    sent::<Job>();
    sent::<What>();
};
