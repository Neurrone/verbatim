//! The closed lists of names a rule file may use, each once.

use crate::known::UiaKnown;
use crate::vocabulary::Vocabulary;

crate::names! {
    /// A control one step from another by its place.
    #[derive(serde::Serialize, serde::Deserialize)]
    OneStep {
        Parent = "parent",
        Previous = "previous",
        Next = "next",
        FirstChild = "first-child",
        LastChild = "last-child",
    }

    /// The kinds of event MSAA sends.
    #[derive(serde::Serialize, serde::Deserialize)]
    MsaaKind {
        Focus = "focus",
        Foreground = "foreground",
        MenuStart = "menu-start",
        MenuEnd = "menu-end",
        Alert = "alert",
        NameChange = "name-change",
        ValueChange = "value-change",
        StateChange = "state-change",
        DescriptionChange = "description-change",
        Selection = "selection",
        SelectionAdd = "selection-add",
        SelectionRemove = "selection-remove",
        SelectionWithin = "selection-within",
        Show = "show",
        Hide = "hide",
        Destroy = "destroy",
        LiveRegionChange = "live-region-change",
    }

    /// The kinds of event UI Automation sends, with the foreground, which
    /// Windows tells of a window whichever backend reads it.
    #[derive(serde::Serialize, serde::Deserialize)]
    UiaKind {
        Focus = "focus",
        Foreground = "foreground",
        MenuStart = "menu-start",
        Alert = "alert",
        NameChange = "name-change",
        ValueChange = "value-change",
        StateChange = "state-change",
        DescriptionChange = "description-change",
        ItemStatusChange = "item-status-change",
        Selection = "selection",
        SelectionAdd = "selection-add",
        SelectionRemove = "selection-remove",
        LiveRegionChange = "live-region-change",
        Notification = "notification",
        WindowOpen = "window-open",
        ToolTipOpen = "tool-tip-open",
        TextChange = "text-change",
    }

    /// The kinds of event that move the focus, which both backends send.
    #[derive(serde::Serialize, serde::Deserialize)]
    FocusKind {
        Focus = "focus",
        Foreground = "foreground",
        MenuStart = "menu-start",
    }

    /// The kinds of event UI Automation sends that carry nothing but their
    /// control: no property, as a change does, and no activity.
    UiaPlainKind {
        Focus = "focus",
        Foreground = "foreground",
        MenuStart = "menu-start",
        Alert = "alert",
        Selection = "selection",
        SelectionAdd = "selection-add",
        SelectionRemove = "selection-remove",
        LiveRegionChange = "live-region-change",
        WindowOpen = "window-open",
        ToolTipOpen = "tool-tip-open",
        TextChange = "text-change",
    }

    /// The property whose change a UI Automation event tells.
    #[derive(serde::Serialize, serde::Deserialize)]
    Property {
        Name = "name",
        HelpText = "help-text",
        ItemStatus = "item-status",
        Value = "value",
        ExpandState = "expand-state",
        ToggleState = "toggle-state",
        IsEnabled = "is-enabled",
    }

    /// A text of a control.
    #[derive(serde::Serialize, serde::Deserialize)]
    Text {
        Name = "name",
        Value = "value",
        Description = "description",
        AutomationId = "automation-id",
        UiaClassName = "uia-class-name",
        Framework = "framework",
        ProviderDescription = "provider-description",
    }

    /// A text of a UI Automation element that the listener has with each event.
    #[derive(serde::Serialize, serde::Deserialize)]
    EarlyText {
        AutomationId = "automation-id",
        UiaClassName = "uia-class-name",
    }

    /// A text that is spoken: the ones a rule can change, and the ones that
    /// can be missing.
    #[derive(serde::Serialize, serde::Deserialize)]
    SpokenText {
        Name = "name",
        Value = "value",
        Description = "description",
    }

    /// Whether a control is there for its content or only for layout.
    #[derive(serde::Serialize, serde::Deserialize)]
    Presentation {
        Layout = "layout",
        Content = "content",
    }

    /// A control pattern of UI Automation.
    #[derive(serde::Serialize, serde::Deserialize)]
    Pattern {
        Value = "value",
        Selection = "selection",
        Text = "text",
        Table = "table",
    }

    /// Something Verbatim does for a type of control.
    #[derive(serde::Serialize, serde::Deserialize)]
    Behaviour {
        EditableText = "editable-text",
        EditableTextWithoutSelectionEvents = "editable-text-without-selection-events",
        Dialog = "dialog",
        TreeViewItem = "tree-view-item",
        ProgressBar = "progress-bar",
        RowNavigation = "row-navigation",
        ValueFromSelection = "value-from-selection",
        ValueAfterListSelection = "value-after-list-selection",
        PositionInDescription = "position-in-description",
        SpokenWhenShown = "spoken-when-shown",
        ValueAfterKeys = "value-after-keys",
    }

    /// A tidying of a text.
    #[derive(serde::Serialize, serde::Deserialize)]
    Transform {
        StripAmpersand = "strip-ampersand",
    }

    /// UI Automation's control types, by its own names.
    #[derive(serde::Serialize, serde::Deserialize)]
    ControlType {
        Button = "Button",
        Calendar = "Calendar",
        CheckBox = "CheckBox",
        ComboBox = "ComboBox",
        Edit = "Edit",
        Hyperlink = "Hyperlink",
        Image = "Image",
        ListItem = "ListItem",
        List = "List",
        Menu = "Menu",
        MenuBar = "MenuBar",
        MenuItem = "MenuItem",
        ProgressBar = "ProgressBar",
        RadioButton = "RadioButton",
        ScrollBar = "ScrollBar",
        Slider = "Slider",
        Spinner = "Spinner",
        StatusBar = "StatusBar",
        Tab = "Tab",
        TabItem = "TabItem",
        Text = "Text",
        ToolBar = "ToolBar",
        ToolTip = "ToolTip",
        Tree = "Tree",
        TreeItem = "TreeItem",
        Custom = "Custom",
        Group = "Group",
        Thumb = "Thumb",
        DataGrid = "DataGrid",
        DataItem = "DataItem",
        Document = "Document",
        SplitButton = "SplitButton",
        Window = "Window",
        Pane = "Pane",
        Header = "Header",
        HeaderItem = "HeaderItem",
        Table = "Table",
        TitleBar = "TitleBar",
        Separator = "Separator",
        SemanticZoom = "SemanticZoom",
        AppBar = "AppBar",
    }
}

/// A control near another.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, serde::Deserialize,
)]
pub enum Relative {
    /// The one control at this place.
    One(OneStep),
    /// Any control above it.
    Ancestor,
    /// Any of its children.
    Child,
    /// The child that is focused or selected, which the control itself is
    /// asked for first.
    ActiveChild,
}

impl Relative {
    /// Its name in a rule file.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::One(step) => step.name(),
            Self::Ancestor => "ancestor",
            Self::Child => "child",
            Self::ActiveChild => "active-child",
        }
    }
}

impl Vocabulary for Relative {
    fn named(name: &str) -> Option<Self> {
        match name {
            "ancestor" => Some(Self::Ancestor),
            "child" => Some(Self::Child),
            "active-child" => Some(Self::ActiveChild),
            _ => OneStep::named(name).map(Self::One),
        }
    }

    fn names() -> Vec<String> {
        let mut names = OneStep::names();
        names.extend([
            Self::Ancestor.name().to_owned(),
            Self::Child.name().to_owned(),
            Self::ActiveChild.name().to_owned(),
        ]);
        names
    }
}

impl From<SpokenText> for Text {
    fn from(text: SpokenText) -> Self {
        match text {
            SpokenText::Name => Self::Name,
            SpokenText::Value => Self::Value,
            SpokenText::Description => Self::Description,
        }
    }
}

impl Pattern {
    /// Whether asking for it is a request of its own, which the element's
    /// other facts do not come with.
    #[must_use]
    pub const fn is_own_request(self) -> bool {
        match self {
            Self::Selection | Self::Table => true,
            Self::Value | Self::Text => false,
        }
    }

    /// The earliest that it is known whether an element has it.
    #[must_use]
    pub const fn known(self) -> UiaKnown {
        match self {
            Self::Text => UiaKnown::Event,
            Self::Value | Self::Selection | Self::Table => UiaKnown::Turn,
        }
    }
}

impl MsaaKind {
    /// Whether `kind = "any"` covers it: only the kinds of version 1.0 are,
    /// so that an older file never refuses events its author did not know.
    #[must_use]
    pub const fn is_in_any(self) -> bool {
        match self {
            Self::Focus
            | Self::Foreground
            | Self::MenuStart
            | Self::MenuEnd
            | Self::Alert
            | Self::NameChange
            | Self::ValueChange
            | Self::StateChange
            | Self::DescriptionChange
            | Self::Selection
            | Self::SelectionAdd
            | Self::SelectionRemove
            | Self::SelectionWithin
            | Self::Show
            | Self::Hide
            | Self::Destroy
            | Self::LiveRegionChange => true,
        }
    }
}

impl UiaKind {
    /// See [`MsaaKind::is_in_any`].
    #[must_use]
    pub const fn is_in_any(self) -> bool {
        match self {
            Self::Focus
            | Self::Foreground
            | Self::MenuStart
            | Self::Alert
            | Self::NameChange
            | Self::ValueChange
            | Self::StateChange
            | Self::DescriptionChange
            | Self::ItemStatusChange
            | Self::Selection
            | Self::SelectionAdd
            | Self::SelectionRemove
            | Self::LiveRegionChange
            | Self::Notification
            | Self::WindowOpen
            | Self::ToolTipOpen
            | Self::TextChange => true,
        }
    }

    /// The properties whose change an event of this kind tells; none for an
    /// event that tells of no change.
    #[must_use]
    pub const fn properties(self) -> &'static [Property] {
        match self {
            Self::NameChange => &[Property::Name],
            Self::DescriptionChange => &[Property::HelpText],
            Self::ItemStatusChange => &[Property::ItemStatus],
            Self::ValueChange => &[Property::Value],
            Self::StateChange => &[
                Property::ExpandState,
                Property::ToggleState,
                Property::IsEnabled,
            ],
            Self::Focus
            | Self::Foreground
            | Self::MenuStart
            | Self::Alert
            | Self::Selection
            | Self::SelectionAdd
            | Self::SelectionRemove
            | Self::LiveRegionChange
            | Self::Notification
            | Self::WindowOpen
            | Self::ToolTipOpen
            | Self::TextChange => &[],
        }
    }
}

impl UiaPlainKind {
    /// The same among every kind.
    #[must_use]
    pub const fn kind(self) -> UiaKind {
        match self {
            Self::Focus => UiaKind::Focus,
            Self::Foreground => UiaKind::Foreground,
            Self::MenuStart => UiaKind::MenuStart,
            Self::Alert => UiaKind::Alert,
            Self::Selection => UiaKind::Selection,
            Self::SelectionAdd => UiaKind::SelectionAdd,
            Self::SelectionRemove => UiaKind::SelectionRemove,
            Self::LiveRegionChange => UiaKind::LiveRegionChange,
            Self::WindowOpen => UiaKind::WindowOpen,
            Self::ToolTipOpen => UiaKind::ToolTipOpen,
            Self::TextChange => UiaKind::TextChange,
        }
    }
}

impl Property {
    /// The kind of event that tells its change.
    #[must_use]
    pub const fn change(self) -> UiaKind {
        match self {
            Self::Name => UiaKind::NameChange,
            Self::HelpText => UiaKind::DescriptionChange,
            Self::ItemStatus => UiaKind::ItemStatusChange,
            Self::Value => UiaKind::ValueChange,
            Self::ExpandState | Self::ToggleState | Self::IsEnabled => UiaKind::StateChange,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_uia_kind_is_plain_or_a_change_or_a_notification() {
        for kind in UiaKind::ALL {
            let plain = UiaPlainKind::ALL.iter().filter(|each| each.kind() == *kind);
            let changes = Property::ALL.iter().copied();
            let changes: Vec<_> = changes.filter(|each| each.change() == *kind).collect();
            assert_eq!(changes, kind.properties(), "{kind:?}");
            let is_other = *kind == UiaKind::Notification || !changes.is_empty();
            assert_eq!(plain.count(), usize::from(!is_other), "{kind:?}");
        }
    }

    #[test]
    fn every_focus_kind_is_sent_by_both_backends() {
        for kind in FocusKind::ALL {
            assert!(MsaaKind::named(kind.name()).is_some());
            assert!(UiaKind::named(kind.name()).is_some());
        }
    }
}
