//! The kinds of job: what one that arrives does to those already there
//! (ADR 0007, "The rewrite", "How a feature's control flow is written"). The
//! reducer gives a job its kind by how it arrived. The table of what each
//! kind of event decides by itself is here too ([`Facts`]).

use verbatim_protocol::peer::EventKind;
use verbatim_protocol::peer::{MergeKey, PeerGeneration, RequestNumber};

use super::acceptance::Named;
use super::pump::Urgency;

/// Who told an event: the listener, of the desktop, or a watch's follow.
/// Only events of one teller
/// are merged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Teller {
    /// This generation of the listener.
    Listener(PeerGeneration),
    /// This follow.
    Follow(RequestNumber),
}

/// What an event's kind alone decides in Core, one row for each kind of the
/// protocol's `event_kinds!`. What depends on more, such as the object, the
/// window or the state at decision time, is judged where that is known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Facts {
    /// The pump its arrival asks for.
    pub(crate) urgency: Urgency,
    /// Its name to the acceptance rules.
    pub(crate) name: NameFrom,
    /// What its job is.
    pub(crate) job: JobKind,
}

/// Where the name an event goes by in `shouldAcceptEvent` comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NameFrom {
    /// Its kind.
    Name(Named),
    /// The property whose change it tells ([`Named::of`]).
    Property,
}

/// What the job of an event is to the jobs around it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum JobKind {
    /// Its event's ([`Kind::Event`]).
    Event,
    /// [`Kind::Other`]: a focus that no arrival queued as one.
    Other,
}

impl Facts {
    /// The row of `kind`.
    #[expect(clippy::match_same_arms, reason = "a table has one row for each kind")]
    pub(crate) const fn of(kind: EventKind) -> Self {
        use NameFrom::Name;
        use Urgency::{Delayed, Now};
        const fn row(urgency: Urgency, name: NameFrom, job: JobKind) -> Facts {
            Facts { urgency, name, job }
        }
        match kind {
            // NVDA's callback asks at once only for a focus
            // (`internalWinEventHandler.py` 193).
            EventKind::MsaaFocus => row(Now, Name(Named::GainFocus), JobKind::Other),
            EventKind::Foreground => row(Delayed, Name(Named::GainFocus), JobKind::Event),
            EventKind::MenuStart => row(Delayed, Name(Named::Other), JobKind::Event),
            EventKind::MenuEnd => row(Delayed, Name(Named::MenuEnd), JobKind::Event),
            EventKind::PopupStart => row(Delayed, Name(Named::Other), JobKind::Event),
            EventKind::PopupEnd => row(Delayed, Name(Named::MenuEnd), JobKind::Event),
            EventKind::SwitchEnd => row(Delayed, Name(Named::SwitchEnd), JobKind::Event),
            EventKind::ScrollingStart => row(Delayed, Name(Named::Other), JobKind::Event),
            EventKind::DesktopSwitch => row(Delayed, Name(Named::DesktopSwitch), JobKind::Event),
            EventKind::Alert => row(Delayed, Name(Named::Alert), JobKind::Event),
            EventKind::NameChange => row(Delayed, Name(Named::Other), JobKind::Event),
            EventKind::ValueChange => row(Delayed, Name(Named::ValueChange), JobKind::Event),
            EventKind::StateChange => row(Delayed, Name(Named::Other), JobKind::Event),
            EventKind::DescriptionChange => row(Delayed, Name(Named::Other), JobKind::Event),
            EventKind::Selection => row(Delayed, Name(Named::Other), JobKind::Event),
            EventKind::SelectionAdd => row(Delayed, Name(Named::Other), JobKind::Event),
            EventKind::SelectionRemove => row(Delayed, Name(Named::Other), JobKind::Event),
            EventKind::SelectionWithin => row(Delayed, Name(Named::Other), JobKind::Event),
            EventKind::Show => row(Delayed, Name(Named::Show), JobKind::Event),
            EventKind::Hide => row(Delayed, Name(Named::Hide), JobKind::Event),
            // Handled before any test (`internalWinEventHandler.py` 101 to 103),
            // and by Core's arrival, which takes none.
            EventKind::Destroy => row(Delayed, Name(Named::Untested), JobKind::Event),
            EventKind::SystemCaret => row(Delayed, Name(Named::Other), JobKind::Event),
            EventKind::LiveRegionChange => row(Delayed, Name(Named::Other), JobKind::Event),
            EventKind::Ia2CaretMoved => row(Delayed, Name(Named::Other), JobKind::Event),
            EventKind::Ia2DocumentLoadComplete => row(Delayed, Name(Named::Other), JobKind::Event),
            EventKind::Ia2AttributeChanged => row(Delayed, Name(Named::Other), JobKind::Event),
            EventKind::Ia2PageChanged => row(Delayed, Name(Named::Other), JobKind::Event),
            // The console's kinds are none of NVDA's tested events.
            EventKind::ConsoleCaret => row(Delayed, Name(Named::Untested), JobKind::Event),
            EventKind::ConsoleUpdateRegion => row(Delayed, Name(Named::Untested), JobKind::Event),
            EventKind::ConsoleUpdateSimple => row(Delayed, Name(Named::Untested), JobKind::Event),
            EventKind::ConsoleUpdateScroll => row(Delayed, Name(Named::Untested), JobKind::Event),
            EventKind::ConsoleLayout => row(Delayed, Name(Named::Untested), JobKind::Event),
            // NVDA names a UI Automation menu's opening `gainFocus`
            // (`UIAHandler/__init__.py` 261).
            EventKind::UiaMenuOpened => row(Delayed, Name(Named::GainFocus), JobKind::Event),
            EventKind::UiaElementSelected => {
                row(Delayed, Name(Named::ElementSelected), JobKind::Event)
            }
            EventKind::UiaWindowOpened => row(Delayed, Name(Named::Other), JobKind::Event),
            // No call in `HandleNotificationEvent` (`UIAHandler/__init__.py`
            // 1063).
            EventKind::UiaNotification => row(Delayed, Name(Named::Untested), JobKind::Event),
            // A UI Automation progress bar's range value change
            // (`UIAHandler/__init__.py` 227 to 239).
            EventKind::UiaProgress => row(Delayed, Name(Named::ValueChange), JobKind::Event),
            EventKind::UiaPropertyChanged => row(Delayed, NameFrom::Property, JobKind::Event),
            EventKind::UiaTextChanged => row(Delayed, Name(Named::Other), JobKind::Event),
            EventKind::UiaTextSelectionChanged => row(Delayed, Name(Named::Other), JobKind::Event),
            // A focus asks at once (`eventHandler.py` 66).
            EventKind::UiaFocus => row(Now, Name(Named::GainFocus), JobKind::Other),
            // Verbatim's own kinds.
            EventKind::TerminalChanged => row(Delayed, Name(Named::Untested), JobKind::Event),
            EventKind::HungWindow => row(Delayed, Name(Named::Untested), JobKind::Event),
        }
    }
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
        match Facts::of(kind).job {
            JobKind::Event => Self::Event(teller, kind, merge),
            JobKind::Other => Self::Other,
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

#[cfg(test)]
mod tests {
    use verbatim_protocol::peer::EventKind as K;
    use verbatim_protocol::peer::fixtures::request;
    use verbatim_protocol::peer::tell::EVENT_KINDS;

    use super::{Facts, JobKind, Kind, Teller};
    use crate::machinery::acceptance::Named;
    use crate::machinery::pump::Urgency::{Delayed, Now};

    /// The pump each kind asks for, its name to the acceptance rules, a
    /// property's change told with no property, and its job's kind. The list is
    /// written out, so that a wrong row of the table fails here.
    #[test]
    fn each_kinds_facts_are_its_own() {
        let expected = [
            (K::MsaaFocus, Now, Named::GainFocus, JobKind::Other),
            (K::Foreground, Delayed, Named::GainFocus, JobKind::Event),
            (K::MenuStart, Delayed, Named::Other, JobKind::Event),
            (K::MenuEnd, Delayed, Named::MenuEnd, JobKind::Event),
            (K::PopupStart, Delayed, Named::Other, JobKind::Event),
            (K::PopupEnd, Delayed, Named::MenuEnd, JobKind::Event),
            (K::SwitchEnd, Delayed, Named::SwitchEnd, JobKind::Event),
            (K::ScrollingStart, Delayed, Named::Other, JobKind::Event),
            (
                K::DesktopSwitch,
                Delayed,
                Named::DesktopSwitch,
                JobKind::Event,
            ),
            (K::Alert, Delayed, Named::Alert, JobKind::Event),
            (K::NameChange, Delayed, Named::Other, JobKind::Event),
            (K::ValueChange, Delayed, Named::ValueChange, JobKind::Event),
            (K::StateChange, Delayed, Named::Other, JobKind::Event),
            (K::DescriptionChange, Delayed, Named::Other, JobKind::Event),
            (K::Selection, Delayed, Named::Other, JobKind::Event),
            (K::SelectionAdd, Delayed, Named::Other, JobKind::Event),
            (K::SelectionRemove, Delayed, Named::Other, JobKind::Event),
            (K::SelectionWithin, Delayed, Named::Other, JobKind::Event),
            (K::Show, Delayed, Named::Show, JobKind::Event),
            (K::Hide, Delayed, Named::Hide, JobKind::Event),
            (K::Destroy, Delayed, Named::Untested, JobKind::Event),
            (K::SystemCaret, Delayed, Named::Other, JobKind::Event),
            (K::LiveRegionChange, Delayed, Named::Other, JobKind::Event),
            (K::Ia2CaretMoved, Delayed, Named::Other, JobKind::Event),
            (
                K::Ia2DocumentLoadComplete,
                Delayed,
                Named::Other,
                JobKind::Event,
            ),
            (
                K::Ia2AttributeChanged,
                Delayed,
                Named::Other,
                JobKind::Event,
            ),
            (K::Ia2PageChanged, Delayed, Named::Other, JobKind::Event),
            (K::ConsoleCaret, Delayed, Named::Untested, JobKind::Event),
            (
                K::ConsoleUpdateRegion,
                Delayed,
                Named::Untested,
                JobKind::Event,
            ),
            (
                K::ConsoleUpdateSimple,
                Delayed,
                Named::Untested,
                JobKind::Event,
            ),
            (
                K::ConsoleUpdateScroll,
                Delayed,
                Named::Untested,
                JobKind::Event,
            ),
            (K::ConsoleLayout, Delayed, Named::Untested, JobKind::Event),
            (K::UiaMenuOpened, Delayed, Named::GainFocus, JobKind::Event),
            (
                K::UiaElementSelected,
                Delayed,
                Named::ElementSelected,
                JobKind::Event,
            ),
            (K::UiaWindowOpened, Delayed, Named::Other, JobKind::Event),
            (K::UiaNotification, Delayed, Named::Untested, JobKind::Event),
            (K::UiaProgress, Delayed, Named::ValueChange, JobKind::Event),
            (K::UiaPropertyChanged, Delayed, Named::Other, JobKind::Event),
            (K::UiaTextChanged, Delayed, Named::Other, JobKind::Event),
            (
                K::UiaTextSelectionChanged,
                Delayed,
                Named::Other,
                JobKind::Event,
            ),
            (K::UiaFocus, Now, Named::GainFocus, JobKind::Other),
            (K::TerminalChanged, Delayed, Named::Untested, JobKind::Event),
            (K::HungWindow, Delayed, Named::Untested, JobKind::Event),
        ];
        assert_eq!(expected.map(|(kind, ..)| kind), EVENT_KINDS);
        let teller = Teller::Follow(request(1));
        for (kind, urgency, named, job) in expected {
            assert_eq!(Facts::of(kind).urgency, urgency, "{kind:?}");
            assert_eq!(Named::of(kind, None), named, "{kind:?}");
            let job = match job {
                JobKind::Event => Kind::Event(teller, kind, None),
                JobKind::Other => Kind::Other,
            };
            assert_eq!(Kind::of_event(teller, kind, None), job, "{kind:?}");
        }
    }
}
