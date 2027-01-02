//! An event a job queues, as NVDA's `queueEvent` does (`eventHandler.py` 48
//! to 67), and the check for one that waits, its `isPendingEvents` (90 to
//! 109). A focus a job queues is no event here: it joins as every focus does
//! ([`Cx::queue_focus`]), and its check is
//! [`focus_waits`](crate::machinery::jobs::queue::focus_waits).

use super::{Ended, EventJob, Job};
use crate::machinery::commands_and_events::event::{EventObject, EventOf};
use crate::machinery::commands_and_events::event_data::{On, RunKind, Runnable};
use crate::machinery::commands_and_events::event_names::Named;
use crate::machinery::cx::Cx;
use crate::machinery::focus::{FocusView, WhichControl, WhichFocus};
use crate::machinery::jobs::failure::GaveUp;
use crate::machinery::reducer::{Decision, Dropped};

/// The object of an event a job queued, as it waits.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(super) enum RaisedOn {
    /// An event's object.
    Element(EventObject),
    /// The focus or one of its ancestors, found again at the event's turn.
    Ancestry(WhichControl),
}

impl RaisedOn {
    /// `on`, raised while `focus` is the focus's record.
    fn of(on: On, focus: FocusView<'_>) -> Self {
        match on {
            On::Element(object) => Self::Element(object),
            on @ (On::Focus(_) | On::Ancestor(_)) => Self::Ancestry(which(&on, focus)),
        }
    }

    /// The object now, as an event's control: the focus, an ancestor of it,
    /// or `None` when it was one of them and is neither now, for which NVDA's
    /// default handlers do nothing: `event_stateChange` speaks for the focus
    /// and its ancestors alone (`NVDAObjects/__init__.py` 1341 to 1356),
    /// among which `setFocusObject` keeps an old focus's object
    /// (`api.py` 126 to 140).
    fn now(self, cx: &Cx) -> Option<On> {
        match self {
            Self::Element(object) => Some(On::Element(object)),
            Self::Ancestry(which) => {
                let found = |core: &crate::core::Core, which: &_| core.focus().find(which);
                cx.read_for(found, which).map(On::from)
            }
        }
    }
}

/// Which control `on` is, as `focus`, the focus's record, stands: two are
/// compared with no call.
fn which(on: &On, focus: FocusView<'_>) -> WhichControl {
    match on {
        On::Focus(handle) => focus.which(handle),
        On::Ancestor(at) => (focus.which_at(at)).unwrap_or(WhichControl::told(None)),
        On::Element(object) => WhichControl::told(Some(object.identity())),
    }
}

/// Which focus queued `on` is, for an event sent to one. An ancestor that was the focus
/// is told by its identity alone, where NVDA has one object of it: only caret events are
/// sent to a focus, and the one question of whether one waits names no control, so
/// nothing is heard of the difference.
fn which_queued(on: &On, focus: FocusView<'_>) -> WhichFocus {
    match on {
        On::Focus(handle) => focus.queued(handle),
        On::Ancestor(at) => {
            let entry = focus.entry(at);
            WhichFocus::told(entry.and_then(|entry| entry.control().identity.clone()))
        }
        On::Element(object) => WhichFocus::told(Some(object.identity())),
    }
}

impl Job {
    /// Whether it is an event named `named`, about `on` when given, `focus`
    /// the focus's record.
    fn is(&self, named: Named, on: Option<&On>, focus: FocusView<'_>) -> bool {
        let named_so = match &self.0 {
            EventJob::Told(event) => event.named() == named,
            EventJob::Raised(kind, _) => kind.named() == named,
        };
        named_so
            && on.is_none_or(|on| {
                let of = match &self.0 {
                    EventJob::Told(event) => match event.identity(focus) {
                        EventOf::Control(which) => which,
                        EventOf::Focus(to) => return to.is(&which_queued(on, focus)),
                        EventOf::Window => return false,
                    },
                    EventJob::Raised(_, RaisedOn::Ancestry(which)) => which.clone(),
                    EventJob::Raised(_, RaisedOn::Element(object)) => {
                        WhichControl::told(Some(object.identity()))
                    }
                };
                of.is(&which(on, focus))
            })
    }
}

impl Cx {
    /// Queues the event of kind `E` about `on` behind what waits, as NVDA's
    /// `queueEvent`: no acceptance rule judges it, it replaces none and none
    /// replaces it, and it asks for a pump as any event but a focus does. At
    /// its turn its object is found again, its data is read, and its list
    /// runs from the top, as [`Cx::run_event`] runs one now. About a focus
    /// or an ancestor that is neither by then, it is dropped.
    ///
    /// The native lists use it first, for a group's collapse
    /// (`sysListView32.py` 436).
    pub fn raise<E: Runnable>(&mut self, on: On) {
        let on = self.with(false, |shared| RaisedOn::of(on, shared.core.focus()));
        self.queue(Job(EventJob::Raised(E::RUNS, on)));
    }

    /// Whether an event of kind `E` waits, about `on` when given, as NVDA's
    /// `isPendingEvents`: the events queued and not begun, one a job queued
    /// among them, and not the running one (`eventHandler.py` 70). It is
    /// asked of the queue as it is now, with no call.
    ///
    /// The caret key's wait asks it of any object, and text areas are to ask
    /// it of their own (`window/edit.py` 1079).
    #[must_use]
    pub fn event_waits<E: Runnable>(&self, on: Option<&On>) -> bool {
        self.with(false, |shared| {
            let focus = shared.core.focus();
            crate::machinery::jobs::queue::event_waits(&shared.jobs, |job| {
                job.is(E::KIND, on, focus)
            })
        })
    }
}

/// The job of an event a job queued: found again, then run from the top, a
/// failure ending only it, as `executeEvent` catches its event's exception.
pub(super) async fn raised(mut cx: Cx, kind: RunKind, on: RaisedOn) -> Result<(), GaveUp> {
    let Some(on) = on.now(&cx) else {
        cx.note(Decision::Dropped(Dropped::LeftAncestry));
        return Ok(());
    };
    run(&mut cx, kind, &on).await
}

/// Runs an event of `kind` about `on` from the top, its data read now.
pub(super) async fn run(cx: &mut Cx, kind: RunKind, on: &On) -> Result<(), GaveUp> {
    match kind.run(cx, on).await {
        Ok(()) | Err(Ended::GaveUp(_) | Ended::Refocused(_)) => Ok(()),
    }
}
