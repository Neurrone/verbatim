//! An event as Core's jobs see it: a tell parsed once, as it becomes an
//! entry, so that its element is a value only the reads of `Cx` take
//! (ADR 0007, "The rewrite", "How Core asks the readers").

use std::sync::Arc;

use verbatim_model::objects::{MsaaIds, objid};
use verbatim_protocol::peer::window::{TellWindow, WindowFacts};
use verbatim_protocol::peer::{
    Cached, CoreRef, DesktopElement, DesktopEvent, DesktopTell, EventKind, FollowedEvent,
    FollowedTell, HungTell, Identity, InNoWindowTell, NoAnswer, NoWindow, NodeWindow, OutpostTell,
    ProcessKey, ProgramOf, TerminalTell, Token, UiaFocusTell, WinEvent, tell::Changed,
};

use super::event_names::Named;
use crate::machinery::processes::question_subject::served;
use crate::machinery::settings_apps_and_rules::rules::Generation;

/// What an event says, by its source and kind, with what its kind brings.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) enum Said {
    /// A `WinEvent`.
    Win(WinEvent),
    /// A UI Automation focus.
    UiaFocus,
    /// Another UI Automation event of the desktop's, which the listener told.
    UiaDesktop(DesktopEvent),
    /// A UI Automation event of a followed element, which an outpost told.
    UiaFollowed(FollowedEvent),
    /// A change signal of a followed terminal.
    Terminal,
    /// A window found hung as an event of it was handled.
    Hung,
}

impl Said {
    /// Its kind.
    #[must_use]
    pub const fn kind(&self) -> EventKind {
        match self {
            Self::Win(event) => event.kind(),
            Self::UiaFocus => EventKind::UiaFocus,
            Self::UiaDesktop(event) => event.kind(),
            Self::UiaFollowed(event) => event.kind(),
            Self::Terminal => EventKind::TerminalChanged,
            Self::Hung => EventKind::HungWindow,
        }
    }
}

/// An event as told, about its object `O`.
#[derive(Debug, serde::Serialize, serde::Deserialize)]
pub struct Event<O = EventObject> {
    said: Said,
    program: ProcessKey,
    window: TellWindow,
    cached: Cached,
    /// The rules it is judged by: those its listener judged it by, or those in
    /// force as an outpost's came. It holds them, so they last as long as it
    /// waits.
    #[serde(with = "crate::machinery::saved::held")]
    rules: Arc<Generation>,
    object: O,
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
#[derive(Debug, serde::Serialize, serde::Deserialize)]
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
#[derive(Debug, serde::Serialize, serde::Deserialize)]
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

impl<O> Event<O> {
    /// NVDA's name for it.
    pub(crate) fn named(&self) -> Named {
        Named::of(self.kind(), self.changed())
    }

    /// What changed, for a property's change, `None` for any other kind.
    pub(crate) fn changed(&self) -> Option<Changed> {
        match &self.said {
            Said::UiaFollowed(event) => event.changed(),
            Said::Win(_) | Said::UiaFocus | Said::UiaDesktop(_) | Said::Terminal | Said::Hung => {
                None
            }
        }
    }

    /// What happened.
    #[must_use]
    pub const fn kind(&self) -> EventKind {
        self.said.kind()
    }

    /// What it says, with what its kind brings.
    #[must_use]
    pub(crate) const fn said(&self) -> &Said {
        &self.said
    }

    /// The program whose object it names.
    #[must_use]
    pub const fn program(&self) -> ProcessKey {
        self.program
    }

    /// The rules it is judged by.
    pub(crate) fn generation(&self) -> &Generation {
        &self.rules
    }

    /// The window it is judged by, with the facts it is judged on.
    #[must_use]
    pub const fn window(&self) -> &TellWindow {
        &self.window
    }

    /// The values cached with it.
    #[must_use]
    pub const fn cached(&self) -> &Cached {
        &self.cached
    }

    /// Its object.
    #[must_use]
    pub const fn object(&self) -> &O {
        &self.object
    }

    /// The UI Automation event `tell` of a followed element, about `object`.
    pub(crate) fn of_followed(tell: FollowedTell, object: O, rules: Arc<Generation>) -> Self {
        Self {
            said: Said::UiaFollowed(tell.event),
            program: tell.process,
            window: tell.window,
            cached: tell.cached,
            rules,
            object,
        }
    }

    /// The terminal's change `tell`, about `object`.
    pub(crate) fn of_terminal(tell: TerminalTell, object: O, rules: Arc<Generation>) -> Self {
        Self {
            said: Said::Terminal,
            program: tell.process,
            window: tell.window,
            cached: tell.cached,
            rules,
            object,
        }
    }

    /// That `window`, served by `program`, was found hung, about `object`.
    pub(crate) fn of_hung(
        (window, program): (Box<WindowFacts>, ProcessKey),
        object: O,
        rules: Arc<Generation>,
    ) -> Self {
        Self {
            said: Said::Hung,
            program,
            window: Ok(Some(window)),
            cached: Cached::default(),
            rules,
            object,
        }
    }

    /// The `WinEvent` `event`, of the window whose facts the drain read as
    /// `window`, served by `program`, about `object`.
    pub(crate) fn of_win(
        event: WinEvent,
        (window, program): (Box<WindowFacts>, ProcessKey),
        object: O,
        rules: Arc<Generation>,
    ) -> Self {
        Self {
            said: Said::Win(event),
            program,
            window: Ok(Some(window)),
            cached: Cached::default(),
            rules,
            object,
        }
    }

    /// An outpost's `tell` of a follow, about `object`, as a watch's item is
    /// about its node.
    pub(crate) fn followed(tell: OutpostTell, object: O, rules: Arc<Generation>) -> Self {
        match tell {
            OutpostTell::Uia(tell) => Self::of_followed(tell, object, rules),
            OutpostTell::Terminal(tell) => Self::of_terminal(tell, object, rules),
            OutpostTell::Hung(HungTell {
                window, process, ..
            }) => Self::of_hung((window, process), object, rules),
        }
    }

    /// The same event, about what `about` makes of its object.
    pub(crate) fn map<P>(self, about: impl FnOnce(O) -> P) -> Event<P> {
        Event {
            said: self.said,
            program: self.program,
            window: self.window,
            cached: self.cached,
            rules: self.rules,
            object: about(self.object),
        }
    }
}

impl Event<EventElement> {
    /// The UI Automation focus `tell`, about its element.
    pub(crate) fn focus(tell: UiaFocusTell, rules: Arc<Generation>) -> Self {
        let identity = tell.identity();
        let object = EventElement::new(tell.token, identity);
        Self {
            said: Said::UiaFocus,
            program: tell.process,
            window: Ok(Some(tell.window)),
            cached: tell.cached,
            rules,
            object,
        }
    }
}

impl Event {
    /// That `window`, served by `program`, was found hung, about the window's
    /// own object.
    pub(crate) fn hung(
        window: Box<WindowFacts>,
        program: ProcessKey,
        rules: Arc<Generation>,
    ) -> Self {
        let of = served(&window, program, ProgramOf::NotRead);
        let object = EventMsaa::of(of, program, objid::WINDOW, 0);
        Self::of_hung((window, program), EventObject::Msaa(object), rules)
    }

    /// The listener's UI Automation event `tell`, about its element in no window.
    pub(crate) fn in_no_window(tell: InNoWindowTell, rules: Arc<Generation>) -> Self {
        let object = EventObject::Followed(tell.identity());
        let InNoWindowTell {
            event,
            cached,
            why,
            program,
            ..
        } = tell;
        Self {
            said: Said::UiaDesktop(event),
            program: program.key,
            window: match why {
                NoWindow::InNone => Ok(None),
                NoWindow::Unread(why) => Err(why),
            },
            cached,
            rules,
            object,
        }
    }

    /// The listener's UI Automation event `tell`, about its element in its window.
    pub(crate) fn listened(tell: DesktopTell, rules: Arc<Generation>) -> Self {
        let DesktopTell {
            event,
            element,
            cached,
            window,
            process,
            ..
        } = tell;
        Self {
            said: Said::UiaDesktop(event),
            program: process,
            window: Ok(Some(window)),
            cached,
            rules,
            object: EventObject::element(element),
        }
    }
}

impl EventObject {
    /// The element `told` names.
    pub(crate) fn element(told: DesktopElement) -> Self {
        let identity = told.identity();
        match told {
            DesktopElement::Element { token, .. } => {
                Self::Element(EventElement { token, identity })
            }
            DesktopElement::Unkept { .. } => Self::Followed(identity),
        }
    }
}
