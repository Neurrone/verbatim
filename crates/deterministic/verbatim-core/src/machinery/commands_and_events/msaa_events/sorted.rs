//! What the drain does with each `WinEvent`, by its kind and its object.

use verbatim_model::objects::objid;
use verbatim_protocol::peer::{WinEvent, WinEventTell};

use crate::machinery::focus::last_queued_focus::MenuStart;

/// What the drain does with an accepted event: the one full match on its kind.
#[derive(Clone, Copy, Debug)]
pub(super) enum Sorted {
    /// It joins the run of focuses and foregrounds.
    Candidate(Candidacy),
    /// It is held for the drain's end.
    ForTheEnd(End),
    /// The input desktop changed.
    DesktopSwitch {
        /// Whether the hook could open it.
        input_desktop_open: bool,
    },
    /// The system caret moved or was shown, which goes to the last queued focus: NVDA
    /// queues either as `caret` on it (`IAccessibleHandler/__init__.py` 634 to 667).
    Caret,
    /// Any other.
    Other(Other),
}

/// What a candidate of a run is: the two kinds the drain gathers into runs
/// (`IAccessibleHandler/__init__.py` 1061 to 1092).
#[derive(Clone, Copy, Debug)]
pub(super) enum Candidacy {
    /// An MSAA focus.
    Focus,
    /// A foreground.
    Foreground,
}

/// An event held for the drain's end.
#[derive(Clone, Copy, Debug)]
pub(super) enum End {
    /// A menu opened.
    Start(MenuStart),
    /// A menu or the task switcher ended.
    Over,
}

/// A `WinEvent` that none of the others is, which alone is queued as itself.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub(in crate::machinery) struct Other(WinEvent);

impl Other {
    /// It.
    pub(in crate::machinery) const fn event(self) -> WinEvent {
        self.0
    }
}

impl Sorted {
    /// What it does with the event of `tell`.
    pub(super) const fn of(tell: &WinEventTell) -> Self {
        let of_caret = tell.ids.object == objid::CARET;
        match tell.event {
            WinEvent::Focus => Self::Candidate(Candidacy::Focus),
            WinEvent::Foreground => Self::Candidate(Candidacy::Foreground),
            WinEvent::MenuStart => Self::ForTheEnd(End::Start(MenuStart::Menu)),
            WinEvent::PopupStart => Self::ForTheEnd(End::Start(MenuStart::Popup)),
            WinEvent::MenuEnd | WinEvent::PopupEnd | WinEvent::SwitchEnd => {
                Self::ForTheEnd(End::Over)
            }
            WinEvent::DesktopSwitch { input_desktop_open } => {
                Self::DesktopSwitch { input_desktop_open }
            }
            WinEvent::SystemCaret | WinEvent::Show if of_caret => Self::Caret,
            event @ (WinEvent::ScrollingStart
            | WinEvent::Alert
            | WinEvent::NameChange
            | WinEvent::ValueChange
            | WinEvent::StateChange
            | WinEvent::DescriptionChange
            | WinEvent::Selection
            | WinEvent::SelectionAdd
            | WinEvent::SelectionRemove
            | WinEvent::SelectionWithin
            | WinEvent::Show
            | WinEvent::Hide
            | WinEvent::Destroy
            | WinEvent::SystemCaret
            | WinEvent::LiveRegionChange
            | WinEvent::Ia2CaretMoved
            | WinEvent::Ia2DocumentLoadComplete
            | WinEvent::Ia2AttributeChanged
            | WinEvent::Ia2PageChanged) => Self::Other(Other(event)),
        }
    }
}
