//! An event as Core's queue holds it: what its source's own intake made of its message
//! ([`uia_events`](super::uia_events) and [`msaa_events`](super::msaa_events)), with the
//! rules in force as it came (ADR 0007, "The rewrite", "How Core asks the readers").

use std::sync::Arc;

use verbatim_model::Role;
use verbatim_model::objects::MsaaIds;
#[cfg(any(test, feature = "sim"))]
use verbatim_protocol::peer::tell::Changed;
use verbatim_protocol::peer::window::WindowFacts;
use verbatim_protocol::peer::{
    CoreRef, EventKind, Identity, NoAnswer, NodeWindow, ProcessKey, Token,
};

use super::event_data::{FeatureEvent, On, chosen_told};
use super::event_judging::{NearWindow, RuleEvent, TakenUia};
use super::event_names::Named;
use super::msaa_events::queued::{MsaaCaret, MsaaEvent};
use super::uia_events::{TerminalEvent, UiaFollowedEvent};
use crate::control_behaviours::behaviours::Judged;
use crate::machinery::cx::Cx;
use crate::machinery::focus::{FocusView, WhichControl, WhichFocus};
use crate::machinery::settings_apps_and_rules::rules::Generation;

/// A queued event.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct Event {
    source: SourceEvent,
    /// The rules it is judged by: those its listener judged it by, or those in
    /// force as an outpost's came. It holds them, so they last as long as it
    /// waits.
    #[serde(with = "crate::machinery::saved::held")]
    rules: Arc<Generation>,
}

/// An event as its own source told it. Each has private fields, and only its source's intake
/// makes one, but for a hung window, which both a reader and the drain find.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery) enum SourceEvent {
    /// A `WinEvent`, of the object it names.
    Msaa(MsaaEvent),
    /// One of the system caret, sent to a focus.
    MsaaCaret(MsaaCaret),
    /// A UI Automation event of the desktop's, as the gate took it.
    UiaDesktop(TakenUia),
    /// A UI Automation event of a followed control.
    UiaFollowed(UiaFollowedEvent),
    /// A change signal of a followed terminal.
    Terminal(TerminalEvent),
    /// A window found hung as an event of it was handled.
    Hung(ServedWindow),
}

/// The window of an event, and the process that serves it, as Core records it.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery) struct ServedWindow {
    pub(super) facts: Box<WindowFacts>,
    pub(super) serving: ProcessKey,
}

impl ServedWindow {
    /// It as an event's window.
    pub(super) const fn told_in(&self) -> ToldIn<'_> {
        (Ok(Some(&self.facts)), self.serving)
    }
}

/// An event's window, `Ok(None)` for none and `Err` for one that was not found, and the
/// process that serves it.
pub(in crate::machinery) type ToldIn<'a> = (Result<Option<&'a WindowFacts>, NoAnswer>, ProcessKey);

/// What a waiting event is about.
pub(super) enum EventOf {
    /// This control.
    Control(WhichControl),
    /// The focus it was sent to.
    Focus(WhichFocus),
    /// A window alone.
    Window,
}

/// Whether a UI Automation focus whose element's keyboard focus was read
/// as `keyboard_focus` names an element with no keyboard focus: NVDA drops
/// one as it arrives, before it is queued (`NVDAObjects/UIA/__init__.py`
/// 1632 to 1636, judged at `UIAHandler/__init__.py` 947), so that
/// `isPendingEvents("gainFocus")` never counts it (`eventHandler.py` 90 to
/// 106). The focus's join judges it ([`Joining::Arrived`](crate::machinery::focus::last_queued_focus::Joining::Arrived)).
pub(crate) fn unfocused(keyboard_focus: Option<&Result<bool, NoAnswer>>) -> bool {
    keyboard_focus == Some(&Ok(false))
}

/// The object an event of the desktop's follow names.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub enum EventObject {
    /// An element the reader that told the event keeps.
    Element(EventElement),
    /// An element the reader keeps nothing for.
    Followed(Identity),
    /// An MSAA object.
    Msaa(EventMsaa),
}

impl EventObject {
    /// Which object it is. One of MSAA is told by its ids, where NVDA compares by calls
    /// the objects that other ids reach.
    pub(crate) fn identity(&self) -> Identity {
        match self {
            Self::Element(element) => element.identity.clone(),
            Self::Followed(identity) => identity.clone(),
            Self::Msaa(object) => Identity::object(object.ids),
        }
    }
}

/// The MSAA object an event names. No reader keeps it, so each read of it asks
/// its program's reader for the object its ids name, as NVDA makes an event's
/// object from them (`winEventToNVDAEvent`,
/// `IAccessibleHandler/__init__.py` 583 to 594).
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct EventMsaa {
    ids: MsaaIds,
    window: NodeWindow,
    program: ProcessKey,
}

impl EventMsaa {
    /// The object `object`, or its child `child`, of `window`, which the program
    /// `program` serves.
    pub(crate) const fn of(
        window: NodeWindow,
        program: ProcessKey,
        object: i32,
        child: i32,
    ) -> Self {
        Self {
            ids: MsaaIds {
                window: window.handle,
                object,
                child,
            },
            window,
            program,
        }
    }

    /// The ids its event named it by.
    pub(crate) const fn ids(&self) -> MsaaIds {
        self.ids
    }

    /// Its window, by which a question about it is judged.
    pub(in crate::machinery) const fn window(&self) -> &NodeWindow {
        &self.window
    }

    /// The program it is asked of.
    pub(in crate::machinery) const fn program(&self) -> ProcessKey {
        self.program
    }
}

/// An event's element, which the reader that told the event keeps. Only
/// [`Cx::read_event`](crate::Cx::read_event) reads it.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct EventElement {
    #[serde(with = "crate::machinery::saved::held")]
    token: CoreRef<Token>,
    identity: Identity,
}

impl EventElement {
    /// The element the reader keeps as `token`, told by `identity`.
    pub(crate) const fn new(token: CoreRef<Token>, identity: Identity) -> Self {
        Self { token, identity }
    }

    /// Which object it is.
    #[must_use]
    pub const fn identity(&self) -> &Identity {
        &self.identity
    }

    /// The reader's reference to it.
    pub(crate) const fn token(&self) -> &CoreRef<Token> {
        &self.token
    }
}

impl Event {
    /// The event `source`, judged by `rules`.
    pub(in crate::machinery) const fn new(source: SourceEvent, rules: Arc<Generation>) -> Self {
        Self { source, rules }
    }

    /// It as the rules see it at its turn, about a control of the focus ancestry whose window
    /// is `of`, `None` for one that no rule is judged on then. That window has the program.
    pub(in crate::machinery) fn for_rules<'a>(
        &'a self,
        of: &'a NodeWindow,
    ) -> Option<RuleEvent<'a>> {
        let program = of.program.name();
        match &self.source {
            SourceEvent::Msaa(event) => event.for_rules(program, &self.rules),
            SourceEvent::UiaFollowed(event) => event.for_rules(program, &self.rules),
            SourceEvent::MsaaCaret(_)
            | SourceEvent::UiaDesktop(_)
            | SourceEvent::Terminal(_)
            | SourceEvent::Hung(_) => None,
        }
    }

    /// NVDA's name for it.
    pub(in crate::machinery) fn named(&self) -> Named {
        match &self.source {
            SourceEvent::UiaFollowed(event) => event.named(),
            SourceEvent::Msaa(_)
            | SourceEvent::MsaaCaret(_)
            | SourceEvent::UiaDesktop(_)
            | SourceEvent::Terminal(_)
            | SourceEvent::Hung(_) => Named::of(self.kind()),
        }
    }

    /// It as features see it, `None` where no handler takes it.
    pub(super) fn for_features(&self) -> Option<FeatureEvent> {
        FeatureEvent::of(self.kind(), self.named(), &self.source)
    }

    /// What it brought of its control for a handler that reads nothing, where the focus
    /// ancestry keeps nothing of it: the role, and the behaviours, unread for an event that
    /// brings no facts. `None` as [`chosen_told`].
    pub(super) fn brought_alone(&self) -> Option<(Option<Role>, Judged)> {
        const NOTHING: Option<(Option<Role>, Judged)> = Some((None, Judged::UNREAD));
        let ((window, _), facts, program) = match &self.source {
            SourceEvent::UiaDesktop(taken) => {
                let event = taken.event();
                (event.told_in(), event.facts(), event.program())
            }
            // A follow names only a process.
            SourceEvent::UiaFollowed(event) => match event.facts() {
                Some(facts) => (event.told_in(), facts, None),
                None => return NOTHING,
            },
            SourceEvent::Msaa(_)
            | SourceEvent::MsaaCaret(_)
            | SourceEvent::Terminal(_)
            | SourceEvent::Hung(_) => return NOTHING,
        };
        let seen_by = self.rules.on(program);
        let behaviours = chosen_told(NearWindow::told(window), facts, seen_by)?;
        Some((facts.role.ok().flatten(), behaviours))
    }

    /// What changed, for a property's change, `None` for any other kind, as the
    /// probe records it.
    #[cfg(any(test, feature = "sim"))]
    pub(crate) const fn changed(&self) -> Option<Changed> {
        match &self.source {
            SourceEvent::UiaFollowed(event) => event.changed(),
            SourceEvent::Msaa(_)
            | SourceEvent::MsaaCaret(_)
            | SourceEvent::UiaDesktop(_)
            | SourceEvent::Terminal(_)
            | SourceEvent::Hung(_) => None,
        }
    }

    /// What happened.
    pub(crate) const fn kind(&self) -> EventKind {
        match &self.source {
            SourceEvent::Msaa(event) => event.event().kind(),
            // A show of the caret is its move too, as NVDA queues either as `caret`.
            SourceEvent::MsaaCaret(_) => EventKind::SystemCaret,
            SourceEvent::UiaDesktop(taken) => taken.event().kind(),
            SourceEvent::UiaFollowed(event) => event.kind(),
            SourceEvent::Terminal(_) => EventKind::TerminalChanged,
            SourceEvent::Hung(_) => EventKind::HungWindow,
        }
    }

    /// Its window, and the process that serves it.
    pub(in crate::machinery) const fn told_in(&self) -> ToldIn<'_> {
        match &self.source {
            SourceEvent::Msaa(event) => event.told_in(),
            SourceEvent::MsaaCaret(event) => event.told_in(),
            SourceEvent::UiaDesktop(taken) => taken.event().told_in(),
            SourceEvent::UiaFollowed(event) => event.told_in(),
            SourceEvent::Terminal(event) => event.told_in(),
            SourceEvent::Hung(window) => window.told_in(),
        }
    }

    /// What it is about as it waits, `focus` the focus's record.
    pub(super) fn identity(&self, focus: FocusView<'_>) -> EventOf {
        let element = |identity| EventOf::Control(WhichControl::told(Some(identity)));
        match &self.source {
            SourceEvent::Msaa(event) => element(event.identity()),
            SourceEvent::MsaaCaret(event) => EventOf::Focus(event.to().clone()),
            SourceEvent::UiaDesktop(taken) => element(taken.event().identity().clone()),
            SourceEvent::UiaFollowed(event) => EventOf::Control(event.of().which(focus)),
            SourceEvent::Terminal(event) => EventOf::Control(event.of().which(focus)),
            SourceEvent::Hung(_) => EventOf::Window,
        }
    }

    /// The control it is about, made once, at its turn. `None` for a caret event whose focus
    /// is no longer the committed one, which is logged, and for a hung window, which is
    /// about no control.
    pub(super) fn on(&self, cx: &Cx) -> Option<On> {
        match &self.source {
            SourceEvent::Msaa(event) => Some(event.on(cx)),
            SourceEvent::MsaaCaret(event) => event.on(cx),
            SourceEvent::UiaDesktop(taken) => Some(taken.event().on()),
            SourceEvent::UiaFollowed(event) => Some(event.of().on()),
            SourceEvent::Terminal(event) => Some(event.of().on()),
            SourceEvent::Hung(_) => None,
        }
    }
}
