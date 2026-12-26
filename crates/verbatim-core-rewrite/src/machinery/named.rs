//! NVDA's names of its events, the one naming of what an event is: the
//! acceptance rules, a told event's data, a run event's log and the check for
//! one that waits all go by it.

use verbatim_model::property::PropertyId;
use verbatim_protocol::peer::EventKind;

use super::kinds::{Facts, NameFrom};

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
    /// `alert`.
    Alert,
    /// `selection`.
    Selection,
    /// `selectionAdd`.
    SelectionAdd,
    /// `selectionRemove`.
    SelectionRemove,
    /// `selectionWithIn`.
    SelectionWithin,
    /// `show`.
    Show,
    /// `hide`.
    Hide,
    /// `destroy`.
    Destroy,
    /// `caret`.
    Caret,
    /// `textChange`.
    TextChange,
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
    /// `UIA_elementSelected`.
    ElementSelected,
    /// `UIA_window_windowOpen`.
    WindowOpened,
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
    /// The name an event of `kind`, telling a change of `property` when it
    /// is a property's change, goes by.
    pub(crate) fn of(kind: EventKind, property: Option<PropertyId>) -> Self {
        match Facts::of(kind).name {
            NameFrom::Name(named) => named,
            NameFrom::Property => property.map_or(Self::Unnamed, Self::of_property),
        }
    }

    /// The name an event goes by in `shouldAcceptEvent`, `None` for a kind
    /// NVDA tests at no point.
    pub(crate) fn tested(kind: EventKind, property: Option<PropertyId>) -> Option<Self> {
        Facts::of(kind).tested.then(|| Self::of(kind, property))
    }

    /// The name of a UI Automation property's change, by NVDA's
    /// `UIAPropertyIdsToNVDAEventNames` (`UIAHandler/__init__.py` 227 to 239).
    const fn of_property(property: PropertyId) -> Self {
        match property {
            PropertyId::Name => Self::Change(ChangedProperty::Name),
            PropertyId::Description => Self::Change(ChangedProperty::Description),
            PropertyId::Value => Self::Change(ChangedProperty::Value),
            PropertyId::States => Self::Change(ChangedProperty::States),
            PropertyId::ItemStatus => Self::ItemStatus,
            PropertyId::Role
            | PropertyId::KeyboardShortcut
            | PropertyId::PositionInSet
            | PropertyId::SetSize
            | PropertyId::Level
            | PropertyId::Rect
            | PropertyId::ClassName
            | PropertyId::AutomationId
            | PropertyId::NativeWindow
            | PropertyId::Process
            | PropertyId::RuntimeId
            | PropertyId::HasKeyboardFocus
            | PropertyId::HasTextPattern
            | PropertyId::Cell
            | PropertyId::TableCounts
            | PropertyId::ValueFromSelection
            | PropertyId::Suggestions
            | PropertyId::RangeValue
            | PropertyId::HasValuePattern
            | PropertyId::ValueIsReadOnly
            | PropertyId::WindowClass
            | PropertyId::ComboBoxList
            | PropertyId::ChildCount
            | PropertyId::MsaaAddress
            | PropertyId::WindowShown
            | PropertyId::UiaProvider
            | PropertyId::ListShortcut
            | PropertyId::ClientChildCount
            | PropertyId::IsContent
            | PropertyId::SystemMenu
            | PropertyId::FrameworkId
            | PropertyId::Ia2Attributes
            | PropertyId::Ia2UniqueId
            | PropertyId::FocusInside
            | PropertyId::WindowFocused
            | PropertyId::ProviderDescription
            | PropertyId::Offscreen
            | PropertyId::ControlType
            | PropertyId::RowSpan
            | PropertyId::ColumnSpan
            | PropertyId::LocalizedControlType
            | PropertyId::AriaRole
            | PropertyId::AriaProperties
            | PropertyId::LandmarkType
            | PropertyId::HasTablePattern
            | PropertyId::HasInvokePattern
            | PropertyId::SelectedInContainer
            | PropertyId::TextCanBeSelected
            | PropertyId::WindowLineCount
            | PropertyId::ContainingGrid
            | PropertyId::RowHeaderText
            | PropertyId::ColumnHeaderText
            | PropertyId::WindowControlId
            | PropertyId::ParentWindowClass
            | PropertyId::TopLevelWindowClass
            | PropertyId::ControllerFor
            | PropertyId::LiveSetting
            | PropertyId::LegacyState
            | PropertyId::LegacyDescription => Self::Unnamed,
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
            Self::Alert => "alert",
            Self::Selection => "selection",
            Self::SelectionAdd => "selectionAdd",
            Self::SelectionRemove => "selectionRemove",
            Self::SelectionWithin => "selectionWithIn",
            Self::Show => "show",
            Self::Hide => "hide",
            Self::Destroy => "destroy",
            Self::Caret => "caret",
            Self::TextChange => "textChange",
            Self::MenuStart => "menuStart",
            Self::MenuEnd => "menuEnd",
            Self::SwitchEnd => "switchEnd",
            Self::DesktopSwitch => "desktopSwitch",
            Self::ScrollingStart => "scrollingStart",
            Self::LiveRegionChange => "liveRegionChange",
            Self::DocumentLoadComplete => "documentLoadComplete",
            Self::Ia2AttributeChange => "IA2AttributeChange",
            Self::PageChange => "pageChange",
            Self::ElementSelected => "UIA_elementSelected",
            Self::WindowOpened => "UIA_window_windowOpen",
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
    use verbatim_model::property::PropertyId;
    use verbatim_protocol::peer::EventKind;

    use super::{ChangedProperty, Named};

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
                changed(PropertyId::Value),
                Named::Change(ChangedProperty::Value),
            ),
            (
                EventKind::UiaPropertyChanged,
                changed(PropertyId::Name),
                Named::Change(ChangedProperty::Name),
            ),
            (
                EventKind::UiaPropertyChanged,
                changed(PropertyId::States),
                Named::Change(ChangedProperty::States),
            ),
            (
                EventKind::UiaPropertyChanged,
                changed(PropertyId::ItemStatus),
                Named::ItemStatus,
            ),
            (
                EventKind::UiaPropertyChanged,
                changed(PropertyId::Rect),
                Named::Unnamed,
            ),
            (EventKind::UiaElementSelected, None, Named::ElementSelected),
            (EventKind::SystemCaret, None, Named::Caret),
            (EventKind::LiveRegionChange, None, Named::LiveRegionChange),
        ];
        for (kind, property, named) in cases {
            assert_eq!(Named::of(kind, property), named, "{kind:?} {property:?}");
        }
    }
}
