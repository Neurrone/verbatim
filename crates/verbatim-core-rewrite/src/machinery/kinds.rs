//! The kinds of job: what one that arrives does to those already there
//! (`books/dev/src/reference/adr/0007-the-rewrite.md`, "How a feature's control flow is written",
//! rule 7). The reducer gives a job its kind by how it arrived.

use verbatim_protocol::peer::EventKind;
use verbatim_protocol::peer::{MergeKey, PeerGeneration, RequestNumber};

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
    /// Another event's, of this teller and kind, with what it is merged by.
    Event(Teller, EventKind, Option<MergeKey>),
    /// Any other.
    Other,
}

impl Kind {
    /// The kind of the job of an event of `kind` that `teller` told, merged
    /// by `merge`, and that is no focus the arrival queued: a follow's focus
    /// is no focus waiting, as only its watch takes it.
    pub(crate) fn of_event(teller: Teller, kind: EventKind, merge: Option<MergeKey>) -> Self {
        match kind {
            EventKind::UiaFocus | EventKind::MsaaFocus => Self::Other,
            EventKind::Foreground
            | EventKind::MenuStart
            | EventKind::MenuEnd
            | EventKind::PopupStart
            | EventKind::PopupEnd
            | EventKind::SwitchEnd
            | EventKind::ScrollingStart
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
            | EventKind::LiveRegionChange
            | EventKind::Ia2CaretMoved
            | EventKind::Ia2DocumentLoadComplete
            | EventKind::Ia2AttributeChanged
            | EventKind::Ia2PageChanged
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
            | EventKind::HungWindow => Self::Event(teller, kind, merge),
        }
    }

    /// Whether a job of this kind replaces a waiting one of kind `waiting`.
    pub(crate) fn replaces(&self, waiting: &Self) -> bool {
        match self {
            Self::Event(_, _, Some(_)) => self == waiting,
            Self::Event(_, _, None) | Self::Command | Self::Focus | Self::Other => false,
        }
    }
}
