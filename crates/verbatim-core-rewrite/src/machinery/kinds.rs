//! The kinds of job: what one that arrives does to those already there
//! (`docs/design/rewrite/design.md`, "Core's queue and its async rules",
//! rule 7). The reducer gives a job its kind by how it arrived.

use verbatim_model::event_kind::EventKind;
use verbatim_model::peer::{AbortedBy, MergeKey, PeerGeneration, RequestNumber, Tell};

/// Who told an event: the listener, of the desktop, or a watch's follow
/// (`docs/design/protocol.md`, changes 3 and 4). Only events of one teller
/// are merged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Teller {
    /// This generation of the listener.
    Listener(PeerGeneration),
    /// This follow.
    Follow(RequestNumber),
}

/// What a job is to the jobs around it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// A key press's.
    Command,
    /// A focus event's.
    Focus,
    /// Another event's, of this teller, with what it is merged by.
    Event(Teller, Option<MergeKey>),
    /// Any other.
    Other,
}

impl Kind {
    /// The kind of the job of `tell`, which `teller` told: a UI Automation
    /// or MSAA focus dropped as it arrives, as `dropped` says, is no focus
    /// waiting, as NVDA never queues it.
    pub(crate) fn of_event(teller: Teller, tell: &Tell, dropped: bool) -> Self {
        match tell.kind {
            EventKind::UiaFocus | EventKind::MsaaFocus if dropped => Self::Other,
            EventKind::UiaFocus | EventKind::MsaaFocus => Self::Focus,
            EventKind::Foreground
            | EventKind::ShellForeground
            | EventKind::MenuStart
            | EventKind::MenuEnd
            | EventKind::PopupStart
            | EventKind::PopupEnd
            | EventKind::SwitchEnd
            | EventKind::DesktopSwitch
            | EventKind::Alert
            | EventKind::NameChange
            | EventKind::ValueChange
            | EventKind::StateChange
            | EventKind::DescriptionChange
            | EventKind::Selection
            | EventKind::SelectionAdd
            | EventKind::SelectionRemove
            | EventKind::SelectionWithin
            | EventKind::Show
            | EventKind::Hide
            | EventKind::Destroy
            | EventKind::SystemCaret
            | EventKind::UiaMenuOpened
            | EventKind::UiaElementSelected
            | EventKind::UiaWindowOpened
            | EventKind::UiaNotification
            | EventKind::UiaProgress
            | EventKind::UiaPropertyChanged
            | EventKind::UiaTextChanged
            | EventKind::UiaTextSelectionChanged
            | EventKind::ConsoleCaret
            | EventKind::ConsoleUpdateRegion
            | EventKind::ConsoleUpdateSimple
            | EventKind::ConsoleUpdateScroll
            | EventKind::ConsoleLayout
            | EventKind::TerminalChanged
            | EventKind::HungWindow => Self::Event(teller, tell.merge_key()),
        }
    }

    /// Whether a job of this kind replaces a waiting one of kind `waiting`.
    pub(crate) fn replaces(&self, waiting: &Self) -> bool {
        match self {
            Self::Event(_, Some(_)) => self == waiting,
            Self::Event(_, None) | Self::Command | Self::Focus | Self::Other => false,
        }
    }

    /// What a waiting job of this kind ends a caret watch as.
    pub(crate) const fn ends_watch(&self) -> Option<AbortedBy> {
        match self {
            Self::Command => Some(AbortedBy::Command),
            Self::Focus => Some(AbortedBy::Focus),
            Self::Event(..) | Self::Other => None,
        }
    }
}
