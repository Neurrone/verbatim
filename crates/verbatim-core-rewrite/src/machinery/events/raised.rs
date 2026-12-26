//! An event a job queues, as NVDA's `queueEvent` does (`eventHandler.py` 48
//! to 67), and the check for one that waits, its `isPendingEvents` (90 to
//! 109). A focus a job queues is no event here: it joins as every focus does
//! ([`Cx::queue_focus`]), and its check is
//! [`Jobs::focus_waits`](crate::machinery::queue::Jobs::focus_waits).

use verbatim_model::objects::EventIds;
use verbatim_protocol::peer::Identity;

use super::{About, Ended, Job};
use crate::machinery::as_of::AsOf;
use crate::machinery::cx::Cx;
use crate::machinery::event::EventObject;
use crate::machinery::failure::GaveUp;
use crate::machinery::focus::{Focus, Place};
use crate::machinery::named::Named;
use crate::machinery::queue::last_focus::SentTo;
use crate::machinery::reducer::{Decision, Dropped};
use crate::machinery::what::{On, RunKind, Runnable};

/// The object of an event a job queued, as it waits.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(super) enum RaisedOn {
    /// An event's object.
    Element(EventObject),
    /// The focus or one of its ancestors, by its place in the commit that
    /// made it, with its identity, by which it is found again once that
    /// commit has been replaced, since a place means nothing after it.
    Ancestry(
        #[serde(with = "crate::machinery::saved::held")] AsOf<Focus, Place>,
        Option<Identity>,
    ),
}

impl RaisedOn {
    /// `on`, raised while `focus` is the focus's record.
    fn of(on: On, focus: &Focus) -> Self {
        match on {
            On::Focus(handle) => Self::Ancestry(handle.at(), handle.control().identity().cloned()),
            On::Ancestor(at) => {
                let entry = focus.entry(&at);
                let identity = entry.and_then(|entry| entry.control().identity.clone());
                Self::Ancestry(at, identity)
            }
            On::Element(object) => Self::Element(object),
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
            Self::Ancestry(at, identity) => {
                let found = |core: &crate::core::Core, (at, identity): &(_, Option<_>)| {
                    core.focus.find(at, identity.as_ref())
                };
                cx.read_for(found, (at, identity)).map(On::from)
            }
        }
    }
}

/// What tells the object of an event from another, as the focus's record
/// stands, so that two are compared with no call. An MSAA object reached by
/// other ids is not matched, where NVDA compares by calls: the check then
/// says that none waits, and one event more is run.
struct Object<'a> {
    /// Its place in the focus ancestry held.
    place: Option<usize>,
    identity: Option<&'a Identity>,
    /// Its event ids, of an MSAA object.
    ids: Option<EventIds>,
}

impl<'a> Object<'a> {
    fn of(place: Option<usize>, identity: Option<&'a Identity>) -> Self {
        let ids = identity.and_then(Identity::event_ids);
        Self {
            place,
            identity,
            ids,
        }
    }

    fn of_element(object: &'a EventObject) -> Self {
        match object {
            EventObject::Element(element) => Self::of(None, element.identity()),
            EventObject::Followed(identity) => Self::of(None, identity.as_ref()),
            EventObject::Msaa(object) => Self {
                place: None,
                identity: None,
                ids: Some(object.ids().event_ids()),
            },
        }
    }

    fn of_on(on: &'a On, focus: &'a Focus) -> Self {
        match on {
            On::Focus(handle) => Self::of(focus.place(&handle.at()), handle.control().identity()),
            On::Ancestor(at) => Self::of(
                focus.place(at),
                focus
                    .entry(at)
                    .and_then(|entry| entry.control().identity.as_ref()),
            ),
            On::Element(object) => Self::of_element(object),
        }
    }

    fn of_raised(on: &'a RaisedOn, focus: &'a Focus) -> Self {
        match on {
            RaisedOn::Ancestry(at, identity) => Self::of(focus.place(at), identity.as_ref()),
            RaisedOn::Element(object) => Self::of_element(object),
        }
    }

    /// The focus an MSAA caret event was sent to, committed or not: at the
    /// focus's place when the focus held is that control.
    fn of_sent(to: &'a SentTo, focus: &Focus) -> Self {
        Self::of(to.is_focus(focus).then_some(0), to.identity())
    }

    /// Whether both are one object.
    fn is(&self, other: &Self) -> bool {
        let identities = self.identity.zip(other.identity);
        (self.place.is_some() && self.place == other.place)
            || (self.ids.is_some() && self.ids == other.ids)
            || identities.is_some_and(|(one, other)| one.is(other))
    }
}

impl Job {
    /// Whether it is an event named `named`, about `on` when given, `focus`
    /// the focus's record.
    fn is(&self, named: Named, on: Option<&On>, focus: &Focus) -> bool {
        let named_so = match &self.0 {
            About::On(event) => event.named() == named,
            About::Focus(event, _) => event.named() == named,
            About::Raised(kind, _) => kind.named() == named,
        };
        named_so
            && on.is_none_or(|on| {
                let asked = Object::of_on(on, focus);
                match &self.0 {
                    About::On(event) => Object::of_on(event.object(), focus).is(&asked),
                    About::Focus(_, to) => Object::of_sent(to, focus).is(&asked),
                    About::Raised(_, on) => Object::of_raised(on, focus).is(&asked),
                }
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
        let on = self.with(false, |shared| RaisedOn::of(on, &shared.core.focus));
        self.queue(Job(About::Raised(E::RUNS, on)));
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
            let focus = &shared.core.focus;
            shared.jobs.event_waits(|job| job.is(E::KIND, on, focus))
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
