//! The interface event each kind of tell comes from: the half of the
//! event-kind table (`event_kinds!`) that names Windows' own events, declared
//! as an exhaustive match over [`EventKind`], so a new kind names its source
//! here or does not compile. And what UI Automation is asked for, on the
//! desktop ([`desktop`]) and on a followed element ([`follow`]): the readers'
//! registration is made from these two, and UI Automation's proxies are told by
//! them what not to raise, so that no kind is in one and not in the other.

use verbatim_model::objects::FollowGroup;
use verbatim_windows_calls::api::uia::UiaPropertyId;
use verbatim_windows_calls::api::uia::numbers::event;
use verbatim_windows_calls::api::uia::numbers::property as uia;
use verbatim_windows_calls::api::{Handled, TreeScope};

use super::event_kinds::DESKTOP_KINDS;
use super::{Changed, DesktopKind, EventKind, FollowedKind, StateBy};

/// The interface event a kind comes from, a UI Automation event by the
/// number UI Automation gives it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Source {
    /// A `WinEvent`. Its number, and the kind each number is to the hook,
    /// are the readers' hook's one table (`LISTENER_EVENTS`, in
    /// `verbatim_reader_process::win_event`).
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
        EventKind::UiaMenuOpened => Source::Uia(event::MENU_OPENED),
        EventKind::UiaElementSelected => Source::Uia(event::ELEMENT_SELECTED),
        EventKind::UiaWindowOpened => Source::Uia(event::WINDOW_OPENED),
        EventKind::UiaNotification => Source::UiaNotification,
        EventKind::UiaProgress => Source::UiaPropertyOf(uia::RANGE_VALUE),
        EventKind::UiaSelectionAdded => Source::Uia(event::ADDED_TO_SELECTION),
        EventKind::UiaSelectionRemoved => Source::Uia(event::REMOVED_FROM_SELECTION),
        EventKind::UiaLiveRegionChanged => Source::Uia(event::LIVE_REGION_CHANGED),
        EventKind::UiaToolTipOpened => Source::Uia(event::TOOL_TIP_OPENED),
        EventKind::UiaSystemAlert => Source::Uia(event::SYSTEM_ALERT),
        EventKind::UiaLayoutInvalidated => Source::Uia(event::LAYOUT_INVALIDATED),
        EventKind::UiaDragStarted => Source::Uia(event::DRAG_START),
        EventKind::UiaDragCancelled => Source::Uia(event::DRAG_CANCEL),
        EventKind::UiaDragCompleted => Source::Uia(event::DRAG_COMPLETE),
        EventKind::UiaDragEffect => Source::UiaPropertyOf(uia::DRAG_DROP_EFFECT),
        EventKind::UiaDropTargetEffect => Source::UiaPropertyOf(uia::DROP_TARGET_EFFECT),
        EventKind::UiaActiveTextPosition => Source::UiaActiveTextPosition,
        EventKind::UiaPropertyChanged => Source::Uia(event::PROPERTY_CHANGED),
        EventKind::UiaTextChanged => Source::Uia(event::TEXT_CHANGED),
        EventKind::UiaTextSelectionChanged => Source::Uia(event::TEXT_SELECTION_CHANGED),
        EventKind::UiaFocus => Source::Uia(event::FOCUS_CHANGED),
        EventKind::TerminalChanged => Source::TerminalSignals,
        EventKind::HungWindow => Source::HungWindow,
    }
}

/// The handler of UI Automation's events of `kind` over `scope`; `None` for
/// a kind that comes from no one event or property of UI Automation's.
fn handled<K: Copy + Into<EventKind>>(kind: K, scope: TreeScope) -> Option<(K, Handled)> {
    let handled = match source(kind.into()) {
        Source::Uia(event) => Handled::Event { event, scope },
        Source::UiaPropertyOf(property) => Handled::Properties {
            properties: vec![property],
            scope,
        },
        Source::UiaNotification => Handled::Notification { scope },
        Source::UiaActiveTextPosition => Handled::ActiveTextPosition { scope },
        Source::WinEvent
        | Source::WinEventOfObject
        | Source::TerminalSignals
        | Source::HungWindow => return None,
    };
    Some((kind, handled))
}

/// What the desktop's group hears, the listener's: every kind of
/// [`DesktopEvent`](super::DesktopEvent), over the desktop's subtree, as NVDA's
/// `_registerGlobalEventHandlers` (`UIAHandler/__init__.py` 592 to 640).
#[must_use]
pub fn desktop() -> Vec<(DesktopKind, Handled)> {
    DESKTOP_KINDS
        .iter()
        .filter_map(|kind| handled(*kind, TreeScope::Subtree))
        .collect()
}

/// What a follow hears on its element, by the follow's group:
/// the followed properties' changes in every group; the caret's in all but
/// a console's, whose text and caret changes reach the outpost another
/// way; and the text's only in the extended group.
// TODO(port): a terminal's signals (`Source::TerminalSignals`), with the
// terminal phase.
#[must_use]
pub fn follow(group: FollowGroup) -> Vec<(FollowedKind, Handled)> {
    let properties = Handled::Properties {
        properties: FOLLOWED.iter().map(|(id, _)| *id).collect(),
        scope: TreeScope::Element,
    };
    let caret = handled(FollowedKind::UiaTextSelectionChanged, TreeScope::Element);
    let text = handled(FollowedKind::UiaTextChanged, TreeScope::Element);
    let (caret, text) = match group {
        FollowGroup::Base => (caret, None),
        FollowGroup::Extended | FollowGroup::Terminal { console: false } => (caret, text),
        FollowGroup::Terminal { console: true } => (None, None),
    };
    std::iter::once((FollowedKind::UiaPropertyChanged, properties))
        .chain(caret)
        .chain(text)
        .collect()
}

/// Makes [`FOLLOWED`], and asks for a row of every [`Changed`].
macro_rules! followed {
    ($($changed:tt: $($property:expr),+;)+) => {
        /// The properties an outpost follows on the focus, and only there, each by
        /// UI Automation's id, with the property Core is told of when it changes:
        /// name, value (of the `Value` or the `RangeValue` pattern, either telling the
        /// one value a control has, as `NVDAObjects/UIA/__init__.py` 2370 to 2375), the
        /// state-bearing toggle, enabled, and expand/collapse properties, the help
        /// text (a description change), the `ControllerFor` relation (suggestions
        /// opened or closed), and the item status, which Core uses for nothing yet, as
        /// only NVDA's app modules act on it. NVDA's local group follows them all but
        /// the range value (`localEventHandlerGroupUIAPropertyIds`,
        /// `UIAHandler/__init__.py` 247), which it follows desktop-wide, for progress
        /// bars anywhere.
        /// The one list: the outpost's registration reads it live, the replay's
        /// delivery of a recorded property change reads it, and through
        /// `verbatim_uia::followed_properties` UI Automation's proxy is told not to
        /// raise these from `WinEvent`s and the event recorder records them.
        pub const FOLLOWED: [(UiaPropertyId, Changed); [$($($property),+),+].len()] =
            [$($(($property, $changed)),+),+];

        /// Not called: a change with no row does not compile here.
        #[expect(unused_parens, clippy::unnested_or_patterns, reason = "each is a row's own")]
        const _: fn(Changed) = |changed| match changed {
            $($changed)|+ => (),
        };
    };
}

followed! {
    (Changed::Name): uia::NAME;
    (Changed::Value): uia::VALUE, uia::RANGE_VALUE;
    (Changed::States(StateBy::ToggleState)): uia::TOGGLE_STATE;
    (Changed::States(StateBy::IsEnabled)): uia::IS_ENABLED;
    (Changed::States(StateBy::ExpandState)): uia::EXPAND_STATE;
    (Changed::Description): uia::HELP_TEXT;
    (Changed::Suggestions): uia::CONTROLLER_FOR;
    (Changed::ItemStatus): uia::ITEM_STATUS;
}

#[cfg(test)]
mod tests {
    use super::super::EVENT_KINDS;
    use super::{Source, source};

    /// A `WinEvent`'s teller is the readers' hook's table's to keep, by its
    /// number (`LISTENER_EVENTS`), so only the sources this module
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
}
