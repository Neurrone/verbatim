//! The interface event each kind of tell comes from: the readers' half of
//! the event-kind table (`verbatim_protocol::peer::tell`'s `event_kinds!`),
//! declared as an exhaustive match over the protocol's [`EventKind`], so a
//! new kind names its source here or does not compile.

use verbatim_protocol::peer::EventKind;
use verbatim_windows_calls::api::uia::UiaPropertyId;

use crate::values::uia;

/// UI Automation event ids, the numbers UI Automation's headers give them.
mod uia_event {
    pub(super) const MENU_OPENED: i32 = 20003;
    pub(super) const PROPERTY_CHANGED: i32 = 20004;
    pub(super) const FOCUS_CHANGED: i32 = 20005;
    pub(super) const ELEMENT_SELECTED: i32 = 20012;
    pub(super) const TEXT_SELECTION_CHANGED: i32 = 20014;
    pub(super) const TEXT_CHANGED: i32 = 20015;
    pub(super) const WINDOW_OPENED: i32 = 20016;
    pub(super) const TOOL_TIP_OPENED: i32 = 20000;
    pub(super) const LAYOUT_INVALIDATED: i32 = 20008;
    pub(super) const ADDED_TO_SELECTION: i32 = 20010;
    pub(super) const REMOVED_FROM_SELECTION: i32 = 20011;
    pub(super) const SYSTEM_ALERT: i32 = 20023;
    pub(super) const LIVE_REGION_CHANGED: i32 = 20024;
    pub(super) const DRAG_START: i32 = 20026;
    pub(super) const DRAG_CANCEL: i32 = 20027;
    pub(super) const DRAG_COMPLETE: i32 = 20028;
}

/// The interface event a kind comes from, a UI Automation event by the
/// number UI Automation gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    /// A `WinEvent`. Its number, and the kind each number is to the hook,
    /// are the readers' hook's one table (`LISTENER_EVENTS`, in
    /// [`crate::win_event`]).
    WinEvent,
    /// A `WinEvent` of one object only: the system caret's location change,
    /// which the readers' hook keeps for the caret's object alone.
    WinEventOfObject,
    /// A UI Automation event, by its event id.
    Uia(i32),
    /// A UI Automation property change of one property only: a progress
    /// bar's range value, and a drag's effects.
    UiaPropertyOf(UiaPropertyId),
    /// UI Automation's notifications, which have a handler of their own.
    UiaNotification,
    /// UI Automation's active text position changes, which have a handler
    /// of their own.
    UiaActiveTextPosition,
    /// Any change signal of a followed terminal: the console host's five
    /// console events, or Windows Terminal's text-changed and caret
    /// events of its element.
    TerminalSignals,
    /// Any event of a window that Windows says is hung.
    HungWindow,
}

/// The interface event a tell of `kind` comes from.
#[must_use]
pub const fn source(kind: EventKind) -> Source {
    match kind {
        EventKind::SystemCaret => Source::WinEventOfObject,
        EventKind::MsaaFocus
        | EventKind::Foreground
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
        | EventKind::LiveRegionChange
        | EventKind::Ia2CaretMoved
        | EventKind::Ia2DocumentLoadComplete
        | EventKind::Ia2AttributeChanged
        | EventKind::Ia2PageChanged
        | EventKind::ConsoleCaret
        | EventKind::ConsoleUpdateRegion
        | EventKind::ConsoleUpdateSimple
        | EventKind::ConsoleUpdateScroll
        | EventKind::ConsoleLayout => Source::WinEvent,
        EventKind::UiaMenuOpened => Source::Uia(uia_event::MENU_OPENED),
        EventKind::UiaElementSelected => Source::Uia(uia_event::ELEMENT_SELECTED),
        EventKind::UiaWindowOpened => Source::Uia(uia_event::WINDOW_OPENED),
        EventKind::UiaNotification => Source::UiaNotification,
        EventKind::UiaProgress => Source::UiaPropertyOf(uia::RANGE_VALUE),
        EventKind::UiaSelectionAdded => Source::Uia(uia_event::ADDED_TO_SELECTION),
        EventKind::UiaSelectionRemoved => Source::Uia(uia_event::REMOVED_FROM_SELECTION),
        EventKind::UiaLiveRegionChanged => Source::Uia(uia_event::LIVE_REGION_CHANGED),
        EventKind::UiaToolTipOpened => Source::Uia(uia_event::TOOL_TIP_OPENED),
        EventKind::UiaSystemAlert => Source::Uia(uia_event::SYSTEM_ALERT),
        EventKind::UiaLayoutInvalidated => Source::Uia(uia_event::LAYOUT_INVALIDATED),
        EventKind::UiaDragStarted => Source::Uia(uia_event::DRAG_START),
        EventKind::UiaDragCancelled => Source::Uia(uia_event::DRAG_CANCEL),
        EventKind::UiaDragCompleted => Source::Uia(uia_event::DRAG_COMPLETE),
        EventKind::UiaDragEffect => Source::UiaPropertyOf(uia::DRAG_DROP_EFFECT),
        EventKind::UiaDropTargetEffect => Source::UiaPropertyOf(uia::DROP_TARGET_EFFECT),
        EventKind::UiaActiveTextPosition => Source::UiaActiveTextPosition,
        EventKind::UiaPropertyChanged => Source::Uia(uia_event::PROPERTY_CHANGED),
        EventKind::UiaTextChanged => Source::Uia(uia_event::TEXT_CHANGED),
        EventKind::UiaTextSelectionChanged => Source::Uia(uia_event::TEXT_SELECTION_CHANGED),
        EventKind::UiaFocus => Source::Uia(uia_event::FOCUS_CHANGED),
        EventKind::TerminalChanged => Source::TerminalSignals,
        EventKind::HungWindow => Source::HungWindow,
    }
}

#[cfg(test)]
mod tests {
    use verbatim_protocol::peer::tell::EVENT_KINDS;
    use verbatim_protocol::peer::{Teller, WinEvent};

    use super::{Source, source};

    /// A `WinEvent`'s teller is the readers' hook's table's to keep, by its
    /// number ([`crate::win_event`]), so only the sources this module
    /// numbers are compared here: each has one teller.
    #[test]
    fn each_interface_event_has_one_teller() {
        let numbered =
            |source: Source| !matches!(source, Source::WinEvent | Source::WinEventOfObject);
        for kind in EVENT_KINDS.iter().filter(|kind| numbered(source(**kind))) {
            for other in EVENT_KINDS {
                if source(*kind) == source(*other) {
                    assert_eq!(
                        kind.entry().teller,
                        other.entry().teller,
                        "{kind:?} and {other:?}"
                    );
                }
            }
        }
    }

    /// A `WinEvent`'s kind comes from a `WinEvent` and carries no cached
    /// property.
    #[test]
    fn a_win_event_comes_from_a_win_event() {
        for event in [
            WinEvent::Focus,
            WinEvent::DesktopSwitch {
                input_desktop_open: true,
            },
            WinEvent::SystemCaret,
        ] {
            let kind = event.kind();
            assert!(
                matches!(source(kind), Source::WinEvent | Source::WinEventOfObject),
                "{kind:?}"
            );
            assert!(kind.entry().cached.is_empty(), "{kind:?}");
        }
        assert_eq!(
            source(WinEvent::Focus.kind()),
            Source::WinEvent,
            "a hooked event"
        );
        assert_eq!(WinEvent::Focus.kind().entry().teller, Teller::ListenerHook);
    }
}
