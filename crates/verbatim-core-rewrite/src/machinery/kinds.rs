//! The kinds of job: what one that arrives does to those already there
//! (ADR 0007, "The rewrite", "How a feature's control flow is written"). The
//! reducer gives a job its kind by how it arrived. The table of what each
//! kind of event decides by itself is here too ([`Facts`]).

use verbatim_protocol::peer::EventKind;
use verbatim_protocol::peer::{MergeKey, PeerGeneration, RequestNumber};

use super::named::{ChangedProperty, Named};
use super::pump::Urgency;
use super::what::Bare;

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
    /// NVDA's name for it.
    pub(super) name: NameFrom,
    /// Whether NVDA tests it by `shouldAcceptEvent` anywhere.
    pub(super) tested: bool,
    /// What its job is, which says the pump it asks for ([`JobKind::urgency`]).
    pub(super) job: JobKind,
}

/// Where NVDA's name for an event comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum NameFrom {
    /// Its kind.
    Name(Named),
    /// The property whose change it tells ([`Named::of`]).
    Property,
}

/// What the job of an event is to the jobs around it: which [`Kind`] it has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum JobKind {
    /// Its event's ([`Kind::Event`]).
    Event,
    /// A focus's ([`Kind::Focus`]).
    Focus,
}

impl JobKind {
    /// The pump one asks for as it arrives: a focus at once, both as its
    /// `WinEvent` is heard (`internalWinEventHandler.py` 193) and as NVDA
    /// queues its `gainFocus` (`eventHandler.py` 66), any other event within
    /// the pump's delay.
    pub(crate) const fn urgency(self) -> Urgency {
        match self {
            Self::Focus => Urgency::Now,
            Self::Event => Urgency::Delayed,
        }
    }
}

impl Facts {
    /// The row of `kind`.
    #[expect(clippy::match_same_arms, reason = "a table has one row for each kind")]
    pub(crate) const fn of(kind: EventKind) -> Self {
        use JobKind::{Event, Focus};
        use NameFrom::Name;
        const fn tested(name: NameFrom, job: JobKind) -> Facts {
            Facts {
                name,
                tested: true,
                job,
            }
        }
        const fn untested(name: NameFrom, job: JobKind) -> Facts {
            Facts {
                name,
                tested: false,
                job,
            }
        }
        match kind {
            EventKind::MsaaFocus => tested(Name(Named::GainFocus), Focus),
            EventKind::Foreground => tested(Name(Named::GainFocus), Event),
            EventKind::MenuStart => tested(Name(Named::MenuStart), Event),
            EventKind::MenuEnd => tested(Name(Named::MenuEnd), Event),
            EventKind::PopupStart => tested(Name(Named::MenuStart), Event),
            EventKind::PopupEnd => tested(Name(Named::MenuEnd), Event),
            EventKind::SwitchEnd => tested(Name(Named::SwitchEnd), Event),
            EventKind::ScrollingStart => tested(Name(Named::ScrollingStart), Event),
            EventKind::DesktopSwitch => tested(Name(Named::DesktopSwitch), Event),
            EventKind::Alert => tested(Name(Named::Bare(Bare::Alert)), Event),
            EventKind::NameChange => tested(Name(Named::Change(ChangedProperty::Name)), Event),
            EventKind::ValueChange => tested(Name(Named::Change(ChangedProperty::Value)), Event),
            EventKind::StateChange => tested(Name(Named::Change(ChangedProperty::States)), Event),
            EventKind::DescriptionChange => {
                tested(Name(Named::Change(ChangedProperty::Description)), Event)
            }
            EventKind::Selection => tested(Name(Named::Bare(Bare::Selection)), Event),
            EventKind::SelectionAdd => tested(Name(Named::Bare(Bare::SelectionAdd)), Event),
            EventKind::SelectionRemove => tested(Name(Named::Bare(Bare::SelectionRemove)), Event),
            EventKind::SelectionWithin => tested(Name(Named::Bare(Bare::SelectionWithin)), Event),
            EventKind::Show => tested(Name(Named::Bare(Bare::Show)), Event),
            EventKind::Hide => tested(Name(Named::Bare(Bare::Hide)), Event),
            // Handled before any test (`internalWinEventHandler.py` 101 to 103),
            // and by Core's arrival, which takes none.
            EventKind::Destroy => untested(Name(Named::Destroy), Event),
            // NVDA's `locationChange`, which it queues as `caret`
            // (`IAccessibleHandler/__init__.py` 634 to 667); no rule names
            // either.
            EventKind::SystemCaret => tested(Name(Named::Bare(Bare::Caret)), Event),
            EventKind::LiveRegionChange => tested(Name(Named::LiveRegionChange), Event),
            EventKind::Ia2CaretMoved => tested(Name(Named::Bare(Bare::Caret)), Event),
            EventKind::Ia2DocumentLoadComplete => tested(Name(Named::DocumentLoadComplete), Event),
            EventKind::Ia2AttributeChanged => tested(Name(Named::Ia2AttributeChange), Event),
            EventKind::Ia2PageChanged => tested(Name(Named::PageChange), Event),
            // NVDA tests none of the console's (`winConsoleHandler.py`).
            EventKind::ConsoleCaret => untested(Name(Named::Bare(Bare::Caret)), Event),
            EventKind::ConsoleUpdateRegion => untested(Name(Named::Unnamed), Event),
            EventKind::ConsoleUpdateSimple => untested(Name(Named::Unnamed), Event),
            EventKind::ConsoleUpdateScroll => untested(Name(Named::Unnamed), Event),
            EventKind::ConsoleLayout => untested(Name(Named::Unnamed), Event),
            // NVDA names a UI Automation menu's opening `gainFocus`
            // (`UIAHandler/__init__.py` 261).
            EventKind::UiaMenuOpened => tested(Name(Named::GainFocus), Event),
            EventKind::UiaElementSelected => {
                tested(Name(Named::Bare(Bare::ElementSelected)), Event)
            }
            EventKind::UiaWindowOpened => tested(Name(Named::Bare(Bare::WindowOpened)), Event),
            // No call in `HandleNotificationEvent` (`UIAHandler/__init__.py`
            // 1063).
            EventKind::UiaNotification => untested(Name(Named::Notification), Event),
            // A UI Automation progress bar's range value change
            // (`UIAHandler/__init__.py` 227 to 239).
            EventKind::UiaProgress => tested(Name(Named::Change(ChangedProperty::Value)), Event),
            // `UIAEventIdsToNVDAEventNames` and `UIAPropertyIdsToNVDAEventNames`
            // (`UIAHandler/__init__.py` 227 to 276).
            EventKind::UiaSelectionAdded => {
                tested(Name(Named::Change(ChangedProperty::States)), Event)
            }
            EventKind::UiaSelectionRemoved => {
                tested(Name(Named::Change(ChangedProperty::States)), Event)
            }
            EventKind::UiaLiveRegionChanged => tested(Name(Named::LiveRegionChange), Event),
            EventKind::UiaToolTipOpened => tested(Name(Named::ToolTipOpened), Event),
            EventKind::UiaSystemAlert => tested(Name(Named::SystemAlert), Event),
            EventKind::UiaLayoutInvalidated => tested(Name(Named::LayoutInvalidated), Event),
            EventKind::UiaDragStarted => {
                tested(Name(Named::Change(ChangedProperty::States)), Event)
            }
            EventKind::UiaDragCancelled => {
                tested(Name(Named::Change(ChangedProperty::States)), Event)
            }
            EventKind::UiaDragCompleted => {
                tested(Name(Named::Change(ChangedProperty::States)), Event)
            }
            EventKind::UiaDragEffect => tested(Name(Named::DragDropEffect), Event),
            EventKind::UiaDropTargetEffect => tested(Name(Named::DropTargetEffect), Event),
            // No call in `HandleActiveTextPositionChangedEvent`
            // (`UIAHandler/__init__.py` 1158).
            EventKind::UiaActiveTextPosition => {
                untested(Name(Named::ActiveTextPositionChanged), Event)
            }
            EventKind::UiaPropertyChanged => tested(NameFrom::Property, Event),
            EventKind::UiaTextChanged => tested(Name(Named::Bare(Bare::TextChange)), Event),
            EventKind::UiaTextSelectionChanged => tested(Name(Named::Bare(Bare::Caret)), Event),
            EventKind::UiaFocus => tested(Name(Named::GainFocus), Focus),
            // Verbatim's own kinds.
            EventKind::TerminalChanged => untested(Name(Named::Unnamed), Event),
            EventKind::HungWindow => untested(Name(Named::Unnamed), Event),
        }
    }
}

/// What a job is to the jobs around it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// A key press's.
    Command,
    /// A focus's: a focus event's, and any other that NVDA queues as a
    /// `gainFocus`.
    Focus,
    /// Another event's, of this teller and kind, with what it is merged by.
    Event(Teller, EventKind, Option<MergeKey>),
    /// Any other.
    Other,
}

/// Where a job stands that replaces a waiting one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stands {
    /// In the place of the one it replaces.
    InItsPlace,
    /// Behind every entry, as one that replaces none.
    Behind,
}

impl Kind {
    /// The kind of the job of an event of `kind` that `teller` told, whose
    /// key is `merge`, merged by it where Core's queue merges the kind.
    pub(crate) fn of_event(teller: Teller, kind: EventKind, merge: Option<MergeKey>) -> Self {
        match Facts::of(kind).job {
            JobKind::Event => Self::Event(teller, kind, merge.and_then(MergeKey::in_core)),
            JobKind::Focus => Self::Focus,
        }
    }

    /// Whether a job of this kind can replace a waiting one.
    pub(crate) const fn merges(&self) -> bool {
        match self {
            Self::Event(_, _, Some(_)) => true,
            Self::Event(_, _, None) | Self::Command | Self::Focus | Self::Other => false,
        }
    }

    /// Whether a job of this kind replaces a waiting one of kind `waiting`.
    pub(crate) fn replaces(&self, waiting: &Self) -> bool {
        self.merges() && self == waiting
    }

    /// Where a job of this kind stands when it replaces a waiting one. The
    /// change of a property told on a follow keeps the older one's place, as
    /// NVDA's UI Automation limiter does
    /// (`nvdaHelper/local/UIAEventLimiter/rateLimitedEventHandler.cpp` 46 to
    /// 51), so it is handled before a focus queued between the two, while its
    /// control still has the focus. Every other event takes the newer place:
    /// MSAA's as NVDA's limiter does
    /// (`IAccessibleHandler/orderedWinEventLimiter.py` 79), and the listener's
    /// UI Automation events as the listener merges them
    /// (`docs/parity/backends.md`, "Two UIA events of one element in one
    /// flush").
    pub(crate) const fn stands(&self) -> Stands {
        match self {
            Self::Event(Teller::Follow(_), EventKind::UiaPropertyChanged, _) => Stands::InItsPlace,
            Self::Event(..) | Self::Command | Self::Focus | Self::Other => Stands::Behind,
        }
    }
}

#[cfg(test)]
mod tests {
    use verbatim_protocol::peer::EventKind as K;
    use verbatim_protocol::peer::fixtures::request;
    use verbatim_protocol::peer::tell::EVENT_KINDS;

    use super::{Facts, JobKind, Kind, Teller};
    use crate::machinery::named::{ChangedProperty, Named};
    use crate::machinery::pump::Urgency::{Delayed, Now};
    use crate::machinery::what::Bare;

    /// The pump each kind asks for, NVDA's name for it, a property's change
    /// told with no property, whether NVDA tests it, and its job's kind. The list is
    /// written out, so that a wrong row of the table fails here.
    #[test]
    fn each_kinds_facts_are_its_own() {
        use JobKind::{Event, Focus};
        use Named as N;
        let expected = [
            (K::MsaaFocus, Now, N::GainFocus, true, Focus),
            (K::Foreground, Delayed, N::GainFocus, true, Event),
            (K::MenuStart, Delayed, N::MenuStart, true, Event),
            (K::MenuEnd, Delayed, N::MenuEnd, true, Event),
            (K::PopupStart, Delayed, N::MenuStart, true, Event),
            (K::PopupEnd, Delayed, N::MenuEnd, true, Event),
            (K::SwitchEnd, Delayed, N::SwitchEnd, true, Event),
            (K::ScrollingStart, Delayed, N::ScrollingStart, true, Event),
            (K::DesktopSwitch, Delayed, N::DesktopSwitch, true, Event),
            (K::Alert, Delayed, N::Bare(Bare::Alert), true, Event),
            (
                K::NameChange,
                Delayed,
                N::Change(ChangedProperty::Name),
                true,
                Event,
            ),
            (
                K::ValueChange,
                Delayed,
                N::Change(ChangedProperty::Value),
                true,
                Event,
            ),
            (
                K::StateChange,
                Delayed,
                N::Change(ChangedProperty::States),
                true,
                Event,
            ),
            (
                K::DescriptionChange,
                Delayed,
                N::Change(ChangedProperty::Description),
                true,
                Event,
            ),
            (K::Selection, Delayed, N::Bare(Bare::Selection), true, Event),
            (
                K::SelectionAdd,
                Delayed,
                N::Bare(Bare::SelectionAdd),
                true,
                Event,
            ),
            (
                K::SelectionRemove,
                Delayed,
                N::Bare(Bare::SelectionRemove),
                true,
                Event,
            ),
            (
                K::SelectionWithin,
                Delayed,
                N::Bare(Bare::SelectionWithin),
                true,
                Event,
            ),
            (K::Show, Delayed, N::Bare(Bare::Show), true, Event),
            (K::Hide, Delayed, N::Bare(Bare::Hide), true, Event),
            (K::Destroy, Delayed, N::Destroy, false, Event),
            (K::SystemCaret, Delayed, N::Bare(Bare::Caret), true, Event),
            (
                K::LiveRegionChange,
                Delayed,
                N::LiveRegionChange,
                true,
                Event,
            ),
            (K::Ia2CaretMoved, Delayed, N::Bare(Bare::Caret), true, Event),
            (
                K::Ia2DocumentLoadComplete,
                Delayed,
                N::DocumentLoadComplete,
                true,
                Event,
            ),
            (
                K::Ia2AttributeChanged,
                Delayed,
                N::Ia2AttributeChange,
                true,
                Event,
            ),
            (K::Ia2PageChanged, Delayed, N::PageChange, true, Event),
            (K::ConsoleCaret, Delayed, N::Bare(Bare::Caret), false, Event),
            (K::ConsoleUpdateRegion, Delayed, N::Unnamed, false, Event),
            (K::ConsoleUpdateSimple, Delayed, N::Unnamed, false, Event),
            (K::ConsoleUpdateScroll, Delayed, N::Unnamed, false, Event),
            (K::ConsoleLayout, Delayed, N::Unnamed, false, Event),
            (K::UiaMenuOpened, Delayed, N::GainFocus, true, Event),
            (
                K::UiaElementSelected,
                Delayed,
                N::Bare(Bare::ElementSelected),
                true,
                Event,
            ),
            (
                K::UiaWindowOpened,
                Delayed,
                N::Bare(Bare::WindowOpened),
                true,
                Event,
            ),
            (K::UiaNotification, Delayed, N::Notification, false, Event),
            (
                K::UiaProgress,
                Delayed,
                N::Change(ChangedProperty::Value),
                true,
                Event,
            ),
            (
                K::UiaSelectionAdded,
                Delayed,
                N::Change(ChangedProperty::States),
                true,
                Event,
            ),
            (
                K::UiaSelectionRemoved,
                Delayed,
                N::Change(ChangedProperty::States),
                true,
                Event,
            ),
            (
                K::UiaLiveRegionChanged,
                Delayed,
                N::LiveRegionChange,
                true,
                Event,
            ),
            (K::UiaToolTipOpened, Delayed, N::ToolTipOpened, true, Event),
            (K::UiaSystemAlert, Delayed, N::SystemAlert, true, Event),
            (
                K::UiaLayoutInvalidated,
                Delayed,
                N::LayoutInvalidated,
                true,
                Event,
            ),
            (
                K::UiaDragStarted,
                Delayed,
                N::Change(ChangedProperty::States),
                true,
                Event,
            ),
            (
                K::UiaDragCancelled,
                Delayed,
                N::Change(ChangedProperty::States),
                true,
                Event,
            ),
            (
                K::UiaDragCompleted,
                Delayed,
                N::Change(ChangedProperty::States),
                true,
                Event,
            ),
            (K::UiaDragEffect, Delayed, N::DragDropEffect, true, Event),
            (
                K::UiaDropTargetEffect,
                Delayed,
                N::DropTargetEffect,
                true,
                Event,
            ),
            (
                K::UiaActiveTextPosition,
                Delayed,
                N::ActiveTextPositionChanged,
                false,
                Event,
            ),
            (K::UiaPropertyChanged, Delayed, N::Unnamed, true, Event),
            (
                K::UiaTextChanged,
                Delayed,
                N::Bare(Bare::TextChange),
                true,
                Event,
            ),
            (
                K::UiaTextSelectionChanged,
                Delayed,
                N::Bare(Bare::Caret),
                true,
                Event,
            ),
            (K::UiaFocus, Now, N::GainFocus, true, Focus),
            (K::TerminalChanged, Delayed, N::Unnamed, false, Event),
            (K::HungWindow, Delayed, N::Unnamed, false, Event),
        ];
        assert_eq!(expected.map(|(kind, ..)| kind), EVENT_KINDS);
        let teller = Teller::Follow(request(1));
        for (kind, urgency, named, tested, job) in expected {
            assert_eq!(Facts::of(kind).job.urgency(), urgency, "{kind:?}");
            assert_eq!(Named::of(kind, None), named, "{kind:?}");
            let judged = tested.then_some(named);
            assert_eq!(Named::tested(kind, None), judged, "{kind:?}");
            let job = match job {
                JobKind::Event => Kind::Event(teller, kind, None),
                JobKind::Focus => Kind::Focus,
            };
            assert_eq!(Kind::of_event(teller, kind, None), job, "{kind:?}");
        }
    }
}
