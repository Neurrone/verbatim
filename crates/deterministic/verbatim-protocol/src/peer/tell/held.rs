//! The tells that hold references, as Core holds them, each turned once
//! from its message's form.
//! Each turn takes the message apart field by field, so a field added to
//! one does not compile until it is placed or left out here.

use super::super::failure::NoAnswer;
use super::super::identity::Identity;
use super::super::message::Worked;
use super::super::program::{AppName, ProcessKey};
use super::super::read::Cached;
use super::super::reference::{CoreRef, Holding, IntoCore, Token};
use super::super::window::{TellWindow, WindowFacts};
use super::{
    DesktopEvent, EventKind, EventStamp, FollowedEvent, HungTell, InNoWindowTell, ReaderChecked,
    ReaderDesktopElement, ReaderDesktopTell, ReaderFollowedTell, ReaderKept, ReaderOutpostTell,
    ReaderTerminalTell, ReaderTold, ReaderUiaFocusTell,
};
use verbatim_model::objects::{ElementKey, Probe};

/// A UI Automation focus, as the listener checked it.
#[derive(Debug)]
pub struct UiaFocusTell {
    /// The element, which the listener keeps.
    pub token: CoreRef<Token>,
    /// Its runtime id.
    pub runtime_id: ElementKey,
    /// The values cached with it.
    pub cached: Cached,
    /// Its nearest window, with the facts it is judged on.
    pub window: Box<WindowFacts>,
    /// What the listener found at delivery.
    pub checked: Checked,
    /// The program that serves it.
    pub process: ProcessKey,
    /// What the reader's callback stamped on it.
    pub stamp: EventStamp,
}

impl UiaFocusTell {
    /// Which object its element is.
    #[must_use]
    pub fn identity(&self) -> Identity {
        Identity::element(self.runtime_id.clone())
    }
}

impl IntoCore for ReaderUiaFocusTell {
    type Core = UiaFocusTell;

    fn into_core(self, by: &mut Holding<'_>) -> UiaFocusTell {
        let Self {
            token,
            runtime_id,
            cached,
            window,
            checked,
            process,
            stamp,
        } = self;
        UiaFocusTell {
            token: token.into_core(by),
            runtime_id,
            cached,
            window,
            checked: checked.into_core(by),
            process,
            stamp,
        }
    }
}

/// A UI Automation event of the desktop's other than a focus, of an element
/// that the listener found in a window.
#[derive(Debug)]
pub struct DesktopTell {
    /// What happened, with what its kind brings.
    pub event: DesktopEvent,
    /// The element.
    pub element: DesktopElement,
    /// The values cached with it.
    pub cached: Cached,
    /// The window it is judged by, with the facts it is judged on.
    pub window: Box<WindowFacts>,
    /// The program that serves it.
    pub process: ProcessKey,
    /// What the reader's callback stamped on it.
    pub stamp: EventStamp,
}

impl IntoCore for ReaderDesktopTell {
    type Core = DesktopTell;

    fn into_core(self, by: &mut Holding<'_>) -> DesktopTell {
        let Self {
            event,
            element,
            cached,
            window,
            process,
            stamp,
        } = self;
        DesktopTell {
            event,
            element: element.into_core(by),
            cached,
            window,
            process,
            stamp,
        }
    }
}

/// A UI Automation event of a followed element, from an outpost.
#[derive(Debug)]
pub struct FollowedTell {
    /// What happened, with what its kind brings.
    pub event: FollowedEvent,
    /// The element.
    pub element: Told,
    /// The values cached with it.
    pub cached: Cached,
    /// The window it is judged by, with the facts it is judged on.
    pub window: TellWindow,
    /// The program that serves it.
    pub process: ProcessKey,
    /// What the reader's callback stamped on it.
    pub stamp: EventStamp,
}

impl IntoCore for ReaderFollowedTell {
    type Core = FollowedTell;

    fn into_core(self, by: &mut Holding<'_>) -> FollowedTell {
        let Self {
            event,
            element,
            cached,
            window,
            process,
            stamp,
        } = self;
        FollowedTell {
            event,
            element: element.into_core(by),
            cached,
            window,
            process,
            stamp,
        }
    }
}

/// A change signal of the terminal the follow names. The message's node is
/// left out, since nothing of Core's reads it.
#[derive(Debug)]
pub struct TerminalTell {
    /// The values cached with it.
    pub cached: Cached,
    /// The window it is judged by.
    pub window: TellWindow,
    /// The program that serves it.
    pub process: ProcessKey,
    /// What the reader's callback stamped on it.
    pub stamp: EventStamp,
}

impl IntoCore for ReaderTerminalTell {
    type Core = TerminalTell;

    fn into_core(self, _by: &mut Holding<'_>) -> TerminalTell {
        let Self {
            node: _,
            cached,
            window,
            process,
            stamp,
        } = self;
        TerminalTell {
            cached,
            window,
            process,
            stamp,
        }
    }
}

/// An event an outpost heard under a follow, by its source and kind.
#[derive(Debug)]
pub enum OutpostTell {
    /// A UI Automation event of the followed element.
    Uia(FollowedTell),
    /// A change signal of the followed terminal.
    Terminal(TerminalTell),
    /// A UI Automation event's window was hung.
    Hung(HungTell),
}

impl OutpostTell {
    /// Its kind.
    #[must_use]
    pub const fn kind(&self) -> EventKind {
        match self {
            Self::Uia(tell) => tell.event.kind(),
            Self::Terminal(_) => EventKind::TerminalChanged,
            Self::Hung(_) => EventKind::HungWindow,
        }
    }
}

impl IntoCore for ReaderOutpostTell {
    type Core = OutpostTell;

    fn into_core(self, by: &mut Holding<'_>) -> OutpostTell {
        match self {
            Self::Uia(tell) => OutpostTell::Uia(tell.into_core(by)),
            Self::Terminal(tell) => OutpostTell::Terminal(tell.into_core(by)),
            Self::Hung(tell) => OutpostTell::Hung(tell),
        }
    }
}

/// The element of a desktop event, which the listener found in a window.
#[derive(Debug)]
pub enum DesktopElement {
    /// An element the listener keeps, whose reference names its window's program.
    Element {
        /// It.
        token: CoreRef<Token>,
        /// Its runtime id.
        runtime_id: ElementKey,
    },
    /// A progress bar, which the listener does not keep.
    Unkept {
        /// Its runtime id.
        runtime_id: ElementKey,
        /// The name of the program that owns its window.
        program: AppName,
    },
}

impl DesktopElement {
    /// Which object it is.
    #[must_use]
    pub fn identity(&self) -> Identity {
        match self {
            Self::Element { runtime_id, .. } | Self::Unkept { runtime_id, .. } => {
                Identity::element(runtime_id.clone())
            }
        }
    }
}

impl InNoWindowTell {
    /// Which object its element is.
    #[must_use]
    pub fn identity(&self) -> Identity {
        Identity::element(self.runtime_id.clone())
    }
}

impl IntoCore for ReaderDesktopElement {
    type Core = DesktopElement;

    fn into_core(self, by: &mut Holding<'_>) -> DesktopElement {
        match self {
            Self::Element { token, runtime_id } => DesktopElement::Element {
                token: token.into_core(by),
                runtime_id,
            },
            Self::Unkept {
                runtime_id,
                program,
            } => DesktopElement::Unkept {
                runtime_id,
                program,
            },
        }
    }
}

/// The UI Automation element an event of a follow names.
#[derive(Debug)]
pub enum Told {
    /// An element the reader keeps.
    Element {
        /// It.
        token: CoreRef<Token>,
        /// Its runtime id.
        runtime_id: ElementKey,
    },
    /// An element the reader keeps nothing for.
    Followed {
        /// Its runtime id.
        runtime_id: ElementKey,
    },
}

impl Told {
    /// Which object it is.
    #[must_use]
    pub fn identity(&self) -> Identity {
        match self {
            Self::Element { runtime_id, .. } | Self::Followed { runtime_id } => {
                Identity::element(runtime_id.clone())
            }
        }
    }
}

impl IntoCore for ReaderTold {
    type Core = Told;

    fn into_core(self, by: &mut Holding<'_>) -> Told {
        match self {
            Self::Element { token, runtime_id } => Told::Element {
                token: token.into_core(by),
                runtime_id,
            },
            Self::Followed { runtime_id } => Told::Followed { runtime_id },
        }
    }
}

/// What the listener found at an event's delivery, by the calls NVDA's
/// handler for it makes.
#[derive(Debug)]
pub struct Checked {
    /// The provider probe of its nearest window, when one was needed.
    pub probe: Option<Probe>,
    /// Whether the element has the keyboard focus, when read, or why the
    /// read has no answer.
    pub keyboard_focus: Option<Result<bool, NoAnswer>>,
    /// Of the elements kept with the event's runtime id.
    pub kept: Kept,
    /// The one worker job that made the calls
    /// (ADR 0011, "Logging and latency").
    pub worked: Worked,
}

impl IntoCore for ReaderChecked {
    type Core = Checked;

    fn into_core(self, by: &mut Holding<'_>) -> Checked {
        let Self {
            probe,
            keyboard_focus,
            kept,
            worked,
        } = self;
        Checked {
            probe,
            keyboard_focus,
            kept: kept.into_core(by),
            worked,
        }
    }
}

/// For each element the listener keeps for a focus event with an event's
/// runtime id, but one that had no keyboard focus as its own event was
/// checked, whether it still has the keyboard focus. A runtime id can be used
/// again, so each answers for itself alone.
#[derive(Debug)]
pub struct Kept(Vec<(CoreRef<Token>, Result<bool, NoAnswer>)>);

impl Kept {
    /// Whether `element` still has the keyboard focus, or why its read has
    /// no answer; `None` for one not among them.
    #[must_use]
    pub fn of(&self, element: &CoreRef<Token>) -> Option<Result<bool, NoAnswer>> {
        let mut kept = self.0.iter();
        kept.find_map(|(each, focused)| each.is(element).then_some(*focused))
    }

    /// Whether more than one was asked: Core's last queued focus is at most one
    /// of them.
    #[must_use]
    pub const fn several(&self) -> bool {
        self.0.len() > 1
    }
}

impl IntoCore for ReaderKept {
    type Core = Kept;

    fn into_core(self, by: &mut Holding<'_>) -> Kept {
        let Self(kept) = self;
        let kept = kept.into_iter();
        Kept(
            kept.map(|(each, focused)| (each.into_core(by), focused))
                .collect(),
        )
    }
}
