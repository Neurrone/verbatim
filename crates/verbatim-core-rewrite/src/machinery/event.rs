//! An event as Core's jobs see it: a tell parsed once, as it becomes an
//! entry, so that its element is a value only [`Cx::read_event`] takes
//! (`docs/design/rewrite/design.md`, "Parsing at the boundary").
//!
//! [`Cx::read_event`]: crate::Cx::read_event

use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::NoAnswer;
use verbatim_model::peer::batch::Malformed;
use verbatim_model::peer::window::TellWindow;
use verbatim_model::peer::{
    Checked, IdRef, Identity, Kept, Payload, ProcessKey, PropertyReads, Tell, ThreadId, Token, Told,
};
use verbatim_model::request::MsaaIds;

/// An event as told, about its object `O`.
#[derive(Debug)]
pub struct Event<O = EventObject> {
    kind: EventKind,
    program: ProcessKey,
    window: TellWindow,
    cached: PropertyReads,
    payload: Payload,
    object: O,
    /// What the listener found at delivery, which Core's acceptance judges.
    checked: Option<Found>,
}

/// What the listener found at an event's delivery, as Core's acceptance
/// keeps it: the wire's check without the worker job's figures, which go
/// into the entry's cause (`docs/design/logging-latency.md`, section 4.1),
/// and without the probe, which the reducer writes as the tell arrives.
#[derive(Debug)]
pub(crate) struct Found {
    /// Whether the element has the keyboard focus, when read, or why the
    /// read has no answer.
    keyboard_focus: Option<Result<bool, NoAnswer>>,
    /// Of the elements kept with the event's runtime id.
    kept: Kept,
}

/// Whether a UI Automation focus whose element's keyboard focus was read
/// as `keyboard_focus` names an element with no keyboard focus: NVDA drops
/// one as it arrives, before it is queued (`NVDAObjects/UIA/__init__.py`
/// 1632 to 1636, judged at `UIAHandler/__init__.py` 947), so that
/// `isPendingEvents("gainFocus")` never counts it (`eventHandler.py` 90 to
/// 106). The one rule, for the tell as it arrives and the event it became.
pub(crate) fn unfocused(keyboard_focus: Option<&Result<bool, NoAnswer>>) -> bool {
    keyboard_focus == Some(&Ok(false))
}

impl Found {
    /// Whether the element has the keyboard focus, when read, or why the
    /// read has no answer.
    pub(crate) const fn keyboard_focus(&self) -> Option<&Result<bool, NoAnswer>> {
        self.keyboard_focus.as_ref()
    }

    /// Of the elements kept with the event's runtime id.
    pub(crate) const fn kept(&self) -> &Kept {
        &self.kept
    }
}

impl From<Checked> for Found {
    fn from(checked: Checked) -> Self {
        let Checked {
            probe: _,
            keyboard_focus,
            kept,
            worked: _,
        } = checked;
        Self {
            keyboard_focus,
            kept,
        }
    }
}

/// The object an event of the desktop's follow names.
#[derive(Debug)]
pub enum EventObject {
    /// An element the reader that told the event keeps.
    Element(EventElement),
    /// An element the reader keeps nothing for, `None` when nothing tells it
    /// from another (Claude, 2026-12-05: a runtime id may be empty, as for an
    /// [`EventElement`]).
    Followed(Option<Identity>),
    /// An MSAA object.
    Msaa(MsaaIds),
}

/// An event's element, which the reader that told the event keeps. Only
/// [`Cx::read_event`](crate::Cx::read_event) reads it.
#[derive(Debug)]
pub struct EventElement {
    token: IdRef<Token>,
    identity: Option<Identity>,
}

impl EventElement {
    /// The element the reader keeps as `token`, told by `identity`.
    pub(crate) const fn new(token: IdRef<Token>, identity: Option<Identity>) -> Self {
        Self { token, identity }
    }

    /// Which object it is, `None` when nothing tells it from another.
    #[must_use]
    pub const fn identity(&self) -> Option<&Identity> {
        self.identity.as_ref()
    }

    /// The reader's reference to it.
    pub(crate) const fn token(&self) -> &IdRef<Token> {
        &self.token
    }
}

impl<O> Event<O> {
    /// What happened.
    #[must_use]
    pub const fn kind(&self) -> EventKind {
        self.kind
    }

    /// The program whose object it names.
    #[must_use]
    pub const fn program(&self) -> ProcessKey {
        self.program
    }

    /// The window it is judged by, with the facts it is judged on.
    #[must_use]
    pub const fn window(&self) -> &TellWindow {
        &self.window
    }

    /// The values cached with it.
    #[must_use]
    pub const fn cached(&self) -> &PropertyReads {
        &self.cached
    }

    /// What its kind brings beyond them.
    #[must_use]
    pub const fn payload(&self) -> &Payload {
        &self.payload
    }

    /// Its object.
    #[must_use]
    pub const fn object(&self) -> &O {
        &self.object
    }

    /// What the listener found at delivery: Core's acceptance alone judges it.
    pub(crate) const fn checked(&self) -> Option<&Found> {
        self.checked.as_ref()
    }

    /// The event `tell` about `object`, as a watch's item is about its node.
    pub(crate) fn about(tell: Tell, object: O) -> Self {
        Self {
            kind: tell.kind,
            program: tell.program(),
            window: tell.window,
            cached: tell.cached,
            payload: tell.payload,
            object,
            checked: tell.checked.map(Found::from),
        }
    }

    /// The same event, about what `about` makes of its object.
    pub(crate) fn map<P>(self, about: impl FnOnce(O) -> P) -> Event<P> {
        Event {
            kind: self.kind,
            program: self.program,
            window: self.window,
            cached: self.cached,
            payload: self.payload,
            object: about(self.object),
            checked: self.checked,
        }
    }
}

impl Event {
    /// Why `tell` is a broken message, refused as it arrives: its payload
    /// is not the one its kind brings ([`Event::agrees`]), or its found
    /// window names thread 0. A reader reads the thread with the window
    /// (`ThreadId`), so a 0 is a reader's defect, not a window it did not
    /// find; the tell's facts, shared with the old crates, hold it as a
    /// bare number.
    pub(crate) fn well_formed(tell: &Tell) -> Result<(), Malformed> {
        if !Self::agrees(tell) || !Self::names_its_api(tell) {
            return Err(Malformed::Kind);
        }
        match &tell.window {
            Ok(Some(facts)) if ThreadId::new(facts.window.thread).is_none() => {
                Err(Malformed::Window)
            }
            Ok(Some(_) | None) | Err(NoAnswer::Gone | NoAnswer::Failed(_) | NoAnswer::Defect) => {
                Ok(())
            }
        }
    }

    /// Whether a focus `tell` names an object of its own API, whatever
    /// becomes of it: a UI Automation focus no MSAA object, an MSAA focus no
    /// UI Automation element. A follow's node is of either.
    const fn names_its_api(tell: &Tell) -> bool {
        match tell.object {
            Told::Msaa(_) => !matches!(tell.kind, EventKind::UiaFocus),
            Told::Element { .. } | Told::Followed { .. } => {
                !matches!(tell.kind, EventKind::MsaaFocus)
            }
            Told::Node(_) => true,
        }
    }

    /// Whether `tell`'s payload is the one its kind brings.
    const fn agrees(tell: &Tell) -> bool {
        matches!(
            (tell.kind, &tell.payload),
            (
                EventKind::UiaPropertyChanged,
                Payload::PropertyChanged { .. }
            ) | (EventKind::UiaNotification, Payload::Notification { .. })
                | (EventKind::UiaProgress, Payload::Progress { .. })
                | (EventKind::DesktopSwitch, Payload::DesktopSwitch { .. })
        ) || (!matches!(
            tell.kind,
            EventKind::UiaPropertyChanged
                | EventKind::UiaNotification
                | EventKind::UiaProgress
                | EventKind::DesktopSwitch
        ) && matches!(tell.payload, Payload::None))
    }

    /// Parses an event of the desktop's follow; `None` for one that names a
    /// node, which only an object's follow tells.
    pub(crate) fn parse(tell: Tell) -> Option<Self> {
        let identity = tell.identity();
        let object = match &tell.object {
            Told::Element { token, .. } => EventObject::Element(EventElement {
                token: token.clone(),
                identity,
            }),
            Told::Followed { .. } => EventObject::Followed(identity),
            Told::Msaa(ids) => EventObject::Msaa(*ids),
            Told::Node(_) => return None,
        };
        Some(Self::about(tell, object))
    }
}
