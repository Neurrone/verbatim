//! NVDA's names of its events, the one naming of what an event is: the
//! acceptance rules, a told event's data, a run event's log and the check for
//! one that waits all go by it. [`nvda_events`] holds one row for each.

use verbatim_protocol::peer::{EventKind, tell};

use super::acceptance::Test;
use super::kinds::{Facts, NameFrom};

/// Gives `$then` one row for each of NVDA's events that is no change of a property:
/// the name NVDA writes, by which rule of its own NVDA's `shouldAcceptEvent` tests it
/// ([`Test`]), and, for one that handlers are run for, their list in
/// `features/events.rs`. An event that handlers come to be run for moves its row.
///
/// - `bare`: its handlers are lent nothing but the control.
/// - `told`: they are lent what its tell brought, by the type of its name in
///   `what/carrying.rs`.
/// - `untaken`: no handlers are run for it when it is told.
macro_rules! nvda_events {
    ($then:ident) => {
        $then! {
            bare: {
                /// An alert.
                Alert "alert" [Toast] => ALERT,
                /// A selection.
                Selection "selection" [Window] => SELECTION,
                /// An addition to a selection.
                SelectionAdd "selectionAdd" [Window] => SELECTION_ADD,
                /// A removal from a selection.
                SelectionRemove "selectionRemove" [Window] => SELECTION_REMOVE,
                /// A change of the selection within a control.
                SelectionWithin "selectionWithIn" [Window] => SELECTION_WITHIN,
                /// A control shown.
                Show "show" [ShowClass] => SHOW,
                /// A control hidden.
                Hide "hide" [Never] => HIDE,
                /// A caret moved.
                Caret "caret" [Window] => CARET,
                /// A change of text.
                TextChange "textChange" [Window] => TEXT_CHANGE,
                /// A UI Automation element selected.
                ElementSelected "UIA_elementSelected" [Window] => ELEMENT_SELECTED,
                /// A UI Automation window opened.
                WindowOpened "UIA_window_windowOpen" [Window] => WINDOW_OPENED,
            }
            told: {
                /// A UI Automation notification.
                Notification "UIA_notification" [Window] => NOTIFICATION,
            }
            untaken: {
                // Focuses, which Core's focus job takes.
                // TODO(port): the foreground, menus and the task switcher, as
                // focuses (ADR 0001, "One ordered focus queue").
                /// A control took the focus.
                GainFocus "gainFocus" [Window],
                /// The focus entered an ancestor, which Core alone raises.
                FocusEntered "focusEntered" [Window],
                /// A menu or a popup started.
                MenuStart "menuStart" [Window],
                /// A menu or a popup ended.
                MenuEnd "menuEnd" [AnyWindow],
                /// The task switcher ended.
                SwitchEnd "switchEnd" [AnyWindow],
                // The machinery's own.
                /// The input desktop changed.
                DesktopSwitch "desktopSwitch" [AnyWindow],
                /// A window was destroyed.
                Destroy "destroy" [Window],
                // TODO(port): the scroll's, live region's and IAccessible2's
                // events, with browse mode.
                /// A scroll began.
                ScrollingStart "scrollingStart" [Window],
                /// A live region changed.
                LiveRegionChange "liveRegionChange" [Window],
                /// A document was loaded.
                DocumentLoadComplete "documentLoadComplete" [Window],
                /// An IAccessible2 attribute changed.
                Ia2AttributeChange "IA2AttributeChange" [Window],
                /// A document's page changed.
                PageChange "pageChange" [Window],
                // TODO(port): UI Automation's desktop-wide events that nothing uses
                // yet, the item status, with the rules of extensions, and the active
                // text position, with browse mode.
                /// A tooltip opened.
                ToolTipOpened "UIA_toolTipOpened" [Window],
                /// A system alert.
                SystemAlert "UIA_systemAlert" [Window],
                /// The layout of an element's children changed.
                LayoutInvalidated "UIA_layoutInvalidated" [Window],
                /// What dropping a dragged element would do changed.
                DragDropEffect "UIA_dragDropEffect" [Window],
                /// What dropping on an element would do changed.
                DropTargetEffect "UIA_dropTargetEffect" [Window],
                /// An element's status changed.
                ItemStatus "UIA_itemStatus" [Window],
                /// The place being read in a text moved.
                ActiveTextPositionChanged "UIA_activeTextPositionChanged" [Window],
                // TODO(port): the terminal's intake.
                /// None: NVDA queues no such event, as the console's updates, a hung
                /// window and the terminal's.
                Unnamed "none of NVDA's" [Window],
            }
        }
    };
}
pub(super) use nvda_events;

/// A property that a change tells, each with an event of NVDA's own.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ChangedProperty {
    /// Its states.
    States,
    /// Its name.
    Name,
    /// Its value.
    Value,
    /// Its description.
    Description,
}

impl ChangedProperty {
    /// The name of its event as NVDA writes it, and what tests the event.
    const fn row(self) -> (&'static str, Test) {
        match self {
            Self::States => ("stateChange", Test::Window),
            Self::Name => ("nameChange", Test::Window),
            Self::Value => ("valueChange", Test::Progress),
            Self::Description => ("descriptionChange", Test::Window),
        }
    }
}

/// Declares [`Named`] from the rows.
macro_rules! named {
    ($($group:ident: {
        $($(#[$doc:meta])* $name:ident $text:literal [$test:ident] $(=> $list:ident)?,)*
    })*) => {
        /// NVDA's name for an event.
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Named {
            /// `stateChange`, `nameChange`, `valueChange` or `descriptionChange`.
            Change(ChangedProperty),
            $($($(#[$doc])* #[doc = concat!("`", $text, "`.")] $name,)*)*
        }

        impl Named {
            /// The name as NVDA writes it, for the log, and what tests the event.
            const fn row(self) -> (&'static str, Test) {
                match self {
                    Self::Change(property) => property.row(),
                    $($(Self::$name => ($text, Test::$test),)*)*
                }
            }
        }
    };
}
nvda_events!(named);

impl Named {
    /// The name an event of `kind`, telling the change `told` when it is a
    /// property's change, goes by.
    pub(crate) fn of(kind: EventKind, told: Option<tell::Changed>) -> Self {
        match Facts::of(kind).name {
            NameFrom::Name(named) => named,
            NameFrom::Property => told.map_or(Self::Unnamed, Self::of_change),
        }
    }

    /// The name an event goes by in `shouldAcceptEvent`, `None` for a kind
    /// NVDA tests at no point.
    pub(crate) fn tested(kind: EventKind, told: Option<tell::Changed>) -> Option<Self> {
        Facts::of(kind).tested.then(|| Self::of(kind, told))
    }

    /// The name of a UI Automation property's change, by NVDA's
    /// `UIAPropertyIdsToNVDAEventNames` (`UIAHandler/__init__.py` 227 to 239).
    const fn of_change(told: tell::Changed) -> Self {
        match told {
            tell::Changed::Name => Self::Change(ChangedProperty::Name),
            tell::Changed::Description => Self::Change(ChangedProperty::Description),
            tell::Changed::Value => Self::Change(ChangedProperty::Value),
            tell::Changed::States(_) => Self::Change(ChangedProperty::States),
            tell::Changed::ItemStatus => Self::ItemStatus,
            tell::Changed::Suggestions => Self::Unnamed,
        }
    }

    /// The name as NVDA writes it, for the log.
    pub(crate) const fn text(self) -> &'static str {
        self.row().0
    }

    /// Which rule of its own `shouldAcceptEvent` tests it by.
    pub(super) const fn test(self) -> Test {
        self.row().1
    }
}

#[cfg(test)]
mod tests {
    use verbatim_protocol::peer::EventKind;
    use verbatim_protocol::peer::tell::{Changed, StateBy};

    use super::Named;

    /// Each kind that handlers are run for, and those named after another kind's event,
    /// by `winEventIDsToNVDAEventNames` (`internalWinEventHandler.py` 32 to 60) and by
    /// the tables of `UIAHandler/__init__.py` (227 to 276).
    #[test]
    fn each_kind_goes_by_nvdas_name() {
        let cases = [
            (EventKind::Alert, None, "alert"),
            (EventKind::Foreground, None, "gainFocus"),
            (EventKind::NameChange, None, "nameChange"),
            (EventKind::ValueChange, None, "valueChange"),
            (EventKind::StateChange, None, "stateChange"),
            (EventKind::DescriptionChange, None, "descriptionChange"),
            (EventKind::Selection, None, "selection"),
            (EventKind::SelectionAdd, None, "selectionAdd"),
            (EventKind::SelectionRemove, None, "selectionRemove"),
            (EventKind::SelectionWithin, None, "selectionWithIn"),
            (EventKind::Show, None, "show"),
            (EventKind::Hide, None, "hide"),
            (EventKind::SystemCaret, None, "caret"),
            (EventKind::LiveRegionChange, None, "liveRegionChange"),
            (EventKind::UiaMenuOpened, None, "gainFocus"),
            (EventKind::UiaElementSelected, None, "UIA_elementSelected"),
            (EventKind::UiaWindowOpened, None, "UIA_window_windowOpen"),
            (EventKind::UiaNotification, None, "UIA_notification"),
            (EventKind::UiaProgress, None, "valueChange"),
            (EventKind::UiaTextChanged, None, "textChange"),
            (EventKind::UiaTextSelectionChanged, None, "caret"),
        ];
        let property = |told, name| (EventKind::UiaPropertyChanged, Some(told), name);
        let properties = [
            property(Changed::Value, "valueChange"),
            property(Changed::Name, "nameChange"),
            property(Changed::Description, "descriptionChange"),
            property(Changed::States(StateBy::ToggleState), "stateChange"),
            property(Changed::ItemStatus, "UIA_itemStatus"),
            property(Changed::Suggestions, "none of NVDA's"),
        ];
        for (kind, told, name) in cases.into_iter().chain(properties) {
            assert_eq!(Named::of(kind, told).text(), name, "{kind:?} {told:?}");
        }
    }
}
