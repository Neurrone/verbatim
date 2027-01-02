//! The kinds of job: what one that arrives does to those already there
//! (ADR 0007, "The rewrite", "How a feature's control flow is written"). The
//! reducer gives a job its kind by how it arrived. The table of what each
//! kind of event decides by itself is here too ([`Facts`]).

use verbatim_protocol::peer::EventKind;
use verbatim_protocol::peer::{MergeKey, PeerGeneration, RequestNumber};

use super::event_names::{ChangedProperty, Named};
use verbatim_jobs::{Stands, Urgency};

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
    pub(super) name: Named,
    /// Whether NVDA tests it by `shouldAcceptEvent` anywhere.
    pub(super) tested: bool,
    /// What its job is, which says the pump it asks for ([`JobKind::urgency`]).
    pub(in crate::machinery) job: JobKind,
    /// Which handlers are run for it when it is told.
    pub(super) runs: Runs,
}

/// Which handlers are run for an event of a kind when it is told.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Runs {
    /// Those of its name, if its name has any.
    ItsNames,
    /// None, though its name has some: it is not ported yet.
    NoneYet,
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
    /// Whether the kind is marked as not ported yet.
    #[cfg(test)]
    pub(crate) fn is_not_yet(self) -> bool {
        self.runs == Runs::NoneYet
    }

    /// The row of `kind`.
    #[expect(clippy::match_same_arms, reason = "a table has one row for each kind")]
    pub(crate) const fn of(kind: EventKind) -> Self {
        use JobKind::{Event, Focus};
        const fn tested(name: Named, job: JobKind) -> Facts {
            Facts {
                name,
                tested: true,
                job,
                runs: Runs::ItsNames,
            }
        }
        const fn untested(name: Named, job: JobKind) -> Facts {
            Facts {
                name,
                tested: false,
                job,
                runs: Runs::ItsNames,
            }
        }
        /// The row of a kind that is named and judged, and does not run its name's
        /// handlers yet. A kind whose name has none takes no such mark.
        const fn not_yet(row: Facts) -> Facts {
            Facts {
                runs: Runs::NoneYet,
                ..row
            }
        }
        match kind {
            EventKind::MsaaFocus => tested(Named::GainFocus, Focus),
            EventKind::Foreground => tested(Named::GainFocus, Event),
            EventKind::MenuStart => tested(Named::MenuStart, Event),
            EventKind::MenuEnd => tested(Named::MenuEnd, Event),
            EventKind::PopupStart => tested(Named::MenuStart, Event),
            EventKind::PopupEnd => tested(Named::MenuEnd, Event),
            EventKind::SwitchEnd => tested(Named::SwitchEnd, Event),
            EventKind::ScrollingStart => tested(Named::ScrollingStart, Event),
            EventKind::DesktopSwitch => tested(Named::DesktopSwitch, Event),
            EventKind::Alert => tested(Named::Alert, Event),
            EventKind::NameChange => tested(Named::Change(ChangedProperty::Name), Event),
            EventKind::ValueChange => tested(Named::Change(ChangedProperty::Value), Event),
            EventKind::StateChange => tested(Named::Change(ChangedProperty::States), Event),
            EventKind::DescriptionChange => {
                tested(Named::Change(ChangedProperty::Description), Event)
            }
            EventKind::Selection => tested(Named::Selection, Event),
            EventKind::SelectionAdd => tested(Named::SelectionAdd, Event),
            EventKind::SelectionRemove => tested(Named::SelectionRemove, Event),
            EventKind::SelectionWithin => tested(Named::SelectionWithin, Event),
            EventKind::Show => tested(Named::Show, Event),
            EventKind::Hide => tested(Named::Hide, Event),
            // Handled before any test (`internalWinEventHandler.py` 101 to 103),
            // and by Core's arrival, which takes none.
            EventKind::Destroy => untested(Named::Destroy, Event),
            // NVDA's `locationChange`, which it queues as `caret`
            // (`IAccessibleHandler/__init__.py` 634 to 667); no rule names
            // either.
            EventKind::SystemCaret => tested(Named::Caret, Event),
            EventKind::LiveRegionChange => tested(Named::LiveRegionChange, Event),
            // TODO(port): with browse mode.
            EventKind::Ia2CaretMoved => not_yet(tested(Named::Caret, Event)),
            EventKind::Ia2DocumentLoadComplete => tested(Named::DocumentLoadComplete, Event),
            EventKind::Ia2AttributeChanged => tested(Named::Ia2AttributeChange, Event),
            EventKind::Ia2PageChanged => tested(Named::PageChange, Event),
            // NVDA tests none of the console's (`winConsoleHandler.py`).
            // TODO(port): its caret, with the console's intake.
            EventKind::ConsoleCaret => not_yet(untested(Named::Caret, Event)),
            EventKind::ConsoleUpdateRegion => untested(Named::Unnamed, Event),
            EventKind::ConsoleUpdateSimple => untested(Named::Unnamed, Event),
            EventKind::ConsoleUpdateScroll => untested(Named::Unnamed, Event),
            EventKind::ConsoleLayout => untested(Named::Unnamed, Event),
            // NVDA names a UI Automation menu's opening `gainFocus`
            // (`UIAHandler/__init__.py` 261).
            EventKind::UiaMenuOpened => tested(Named::GainFocus, Event),
            EventKind::UiaElementSelected => tested(Named::ElementSelected, Event),
            EventKind::UiaWindowOpened => tested(Named::WindowOpened, Event),
            // No call in `HandleNotificationEvent` (`UIAHandler/__init__.py`
            // 1063).
            EventKind::UiaNotification => untested(Named::Notification, Event),
            // A UI Automation progress bar's range value change
            // (`UIAHandler/__init__.py` 227 to 239).
            // TODO(port): its intake. A focused bar's value is told twice, by this and by
            // the change its follow hears, so the intake leaves out the focus.
            EventKind::UiaProgress => not_yet(tested(Named::Change(ChangedProperty::Value), Event)),
            // `UIAEventIdsToNVDAEventNames` and `UIAPropertyIdsToNVDAEventNames`
            // (`UIAHandler/__init__.py` 227 to 276).
            // TODO(port): an addition to and a removal from a selection, and a drag's
            // start and end below, whose states a read finds.
            EventKind::UiaSelectionAdded => {
                not_yet(tested(Named::Change(ChangedProperty::States), Event))
            }
            EventKind::UiaSelectionRemoved => {
                not_yet(tested(Named::Change(ChangedProperty::States), Event))
            }
            EventKind::UiaLiveRegionChanged => tested(Named::LiveRegionChange, Event),
            EventKind::UiaToolTipOpened => tested(Named::ToolTipOpened, Event),
            EventKind::UiaSystemAlert => tested(Named::SystemAlert, Event),
            EventKind::UiaLayoutInvalidated => tested(Named::LayoutInvalidated, Event),
            EventKind::UiaDragStarted => {
                not_yet(tested(Named::Change(ChangedProperty::States), Event))
            }
            EventKind::UiaDragCancelled => {
                not_yet(tested(Named::Change(ChangedProperty::States), Event))
            }
            EventKind::UiaDragCompleted => {
                not_yet(tested(Named::Change(ChangedProperty::States), Event))
            }
            EventKind::UiaDragEffect => tested(Named::DragDropEffect, Event),
            EventKind::UiaDropTargetEffect => tested(Named::DropTargetEffect, Event),
            // No call in `HandleActiveTextPositionChangedEvent`
            // (`UIAHandler/__init__.py` 1158).
            EventKind::UiaActiveTextPosition => untested(Named::ActiveTextPositionChanged, Event),
            // Each goes by its property ([`Named::of_change`]).
            EventKind::UiaPropertyChanged => tested(Named::Unnamed, Event),
            EventKind::UiaTextChanged => tested(Named::TextChange, Event),
            EventKind::UiaTextSelectionChanged => tested(Named::Caret, Event),
            EventKind::UiaFocus => tested(Named::GainFocus, Focus),
            // Verbatim's own kinds.
            EventKind::TerminalChanged => untested(Named::Unnamed, Event),
            EventKind::HungWindow => untested(Named::Unnamed, Event),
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
    Event(Teller, EventKind, Option<MergeKey<'static>>),
    /// Any other.
    Other,
}

impl Kind {
    /// The kind of the job of an event of `kind` that `teller` told, whose
    /// key is `merge`, merged by it where Core's queue merges the kind.
    pub(crate) fn of_event(teller: Teller, kind: EventKind, merge: Option<MergeKey<'_>>) -> Self {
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
