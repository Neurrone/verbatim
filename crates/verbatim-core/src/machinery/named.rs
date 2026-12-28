//! NVDA's names of its events, the one naming of what an event is: the
//! acceptance rules, a told event's data, a run event's log and the check for
//! one that waits all go by it.

use verbatim_protocol::peer::{EventKind, tell};

use super::kinds::{Facts, NameFrom};
use super::what::Bare;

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

/// NVDA's name for an event.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Named {
    /// `gainFocus`.
    GainFocus,
    /// `focusEntered`.
    FocusEntered,
    /// `stateChange`, `nameChange`, `valueChange` or `descriptionChange`.
    Change(ChangedProperty),
    /// One that carries nothing.
    Bare(Bare),
    /// `destroy`.
    Destroy,
    /// `menuStart`, a menu's or a popup's.
    MenuStart,
    /// `menuEnd`, a menu's or a popup's.
    MenuEnd,
    /// `switchEnd`.
    SwitchEnd,
    /// `desktopSwitch`.
    DesktopSwitch,
    /// `scrollingStart`.
    ScrollingStart,
    /// `liveRegionChange`.
    LiveRegionChange,
    /// `documentLoadComplete`.
    DocumentLoadComplete,
    /// `IA2AttributeChange`.
    Ia2AttributeChange,
    /// `pageChange`.
    PageChange,
    /// `UIA_notification`.
    Notification,
    /// `UIA_toolTipOpened`.
    ToolTipOpened,
    /// `UIA_systemAlert`.
    SystemAlert,
    /// `UIA_layoutInvalidated`.
    LayoutInvalidated,
    /// `UIA_dragDropEffect`.
    DragDropEffect,
    /// `UIA_dropTargetEffect`.
    DropTargetEffect,
    /// `UIA_itemStatus`.
    ItemStatus,
    /// `UIA_activeTextPositionChanged`.
    ActiveTextPositionChanged,
    /// None: NVDA queues no such event, as the console's updates and a hung
    /// window.
    Unnamed,
}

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
        match self {
            Self::GainFocus => "gainFocus",
            Self::FocusEntered => "focusEntered",
            Self::Change(ChangedProperty::States) => "stateChange",
            Self::Change(ChangedProperty::Name) => "nameChange",
            Self::Change(ChangedProperty::Value) => "valueChange",
            Self::Change(ChangedProperty::Description) => "descriptionChange",
            Self::Bare(Bare::Alert) => "alert",
            Self::Bare(Bare::Selection) => "selection",
            Self::Bare(Bare::SelectionAdd) => "selectionAdd",
            Self::Bare(Bare::SelectionRemove) => "selectionRemove",
            Self::Bare(Bare::SelectionWithin) => "selectionWithIn",
            Self::Bare(Bare::Show) => "show",
            Self::Bare(Bare::Hide) => "hide",
            Self::Destroy => "destroy",
            Self::Bare(Bare::Caret) => "caret",
            Self::Bare(Bare::TextChange) => "textChange",
            Self::MenuStart => "menuStart",
            Self::MenuEnd => "menuEnd",
            Self::SwitchEnd => "switchEnd",
            Self::DesktopSwitch => "desktopSwitch",
            Self::ScrollingStart => "scrollingStart",
            Self::LiveRegionChange => "liveRegionChange",
            Self::DocumentLoadComplete => "documentLoadComplete",
            Self::Ia2AttributeChange => "IA2AttributeChange",
            Self::PageChange => "pageChange",
            Self::Bare(Bare::ElementSelected) => "UIA_elementSelected",
            Self::Bare(Bare::WindowOpened) => "UIA_window_windowOpen",
            Self::Notification => "UIA_notification",
            Self::ToolTipOpened => "UIA_toolTipOpened",
            Self::SystemAlert => "UIA_systemAlert",
            Self::LayoutInvalidated => "UIA_layoutInvalidated",
            Self::ItemStatus => "UIA_itemStatus",
            Self::DragDropEffect => "UIA_dragDropEffect",
            Self::DropTargetEffect => "UIA_dropTargetEffect",
            Self::ActiveTextPositionChanged => "UIA_activeTextPositionChanged",
            Self::Unnamed => "none of NVDA's",
        }
    }
}

#[cfg(test)]
mod tests {
    use verbatim_protocol::peer::EventKind;
    use verbatim_protocol::peer::tell::{self, StateBy};

    use super::{Bare, ChangedProperty, Named};

    #[test]
    fn each_kind_goes_by_nvdas_name() {
        let changed = Some;
        let cases = [
            (EventKind::UiaMenuOpened, None, Named::GainFocus),
            (EventKind::Foreground, None, Named::GainFocus),
            (
                EventKind::UiaProgress,
                None,
                Named::Change(ChangedProperty::Value),
            ),
            (
                EventKind::UiaPropertyChanged,
                changed(tell::Changed::Value),
                Named::Change(ChangedProperty::Value),
            ),
            (
                EventKind::UiaPropertyChanged,
                changed(tell::Changed::Name),
                Named::Change(ChangedProperty::Name),
            ),
            (
                EventKind::UiaPropertyChanged,
                changed(tell::Changed::States(StateBy::ToggleState)),
                Named::Change(ChangedProperty::States),
            ),
            (
                EventKind::UiaPropertyChanged,
                changed(tell::Changed::ItemStatus),
                Named::ItemStatus,
            ),
            (
                EventKind::UiaPropertyChanged,
                changed(tell::Changed::Suggestions),
                Named::Unnamed,
            ),
            (
                EventKind::UiaElementSelected,
                None,
                Named::Bare(Bare::ElementSelected),
            ),
            (EventKind::SystemCaret, None, Named::Bare(Bare::Caret)),
            (EventKind::LiveRegionChange, None, Named::LiveRegionChange),
        ];
        for (kind, told, named) in cases {
            assert_eq!(Named::of(kind, told), named, "{kind:?} {told:?}");
        }
    }
}
