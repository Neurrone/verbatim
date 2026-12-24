//! The closed lists of names a rule file may use, each once.

use std::fmt::Debug;

/// A closed list of names.
pub(crate) trait Vocabulary: Copy + Debug + PartialEq {
    /// The value of this name, or `None` for a name that is not in the list.
    fn named(name: &str) -> Option<Self>;
    /// Every name, for a suggestion.
    fn names() -> Vec<String>;
}

macro_rules! names {
    ($($(#[$meta:meta])* $kind:ident { $($variant:ident = $name:literal,)+ })+) => {$(
        $(#[$meta])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub enum $kind {
            $(#[doc = concat!("`", $name, "`.")] $variant,)+
        }

        impl $kind {
            /// Every one, in the design's order.
            pub const ALL: &[Self] = &[$(Self::$variant),+];

            /// Its name in a rule file.
            #[must_use]
            pub const fn name(self) -> &'static str {
                match self { $(Self::$variant => $name),+ }
            }
        }

        impl $crate::names::Vocabulary for $kind {
            fn named(name: &str) -> Option<Self> {
                match name { $($name => Some(Self::$variant),)+ _ => None }
            }

            fn names() -> Vec<String> {
                Self::ALL.iter().map(|each| each.name().to_owned()).collect()
            }
        }
    )+};
}
pub(crate) use names;

names! {
    /// A fact a rule can match.
    Fact {
        WindowClass = "window-class",
        RawWindowClass = "raw-window-class",
        UnwrappedWindowClass = "unwrapped-window-class",
        TopLevelWindowClass = "top-level-window-class",
        ParentWindowClass = "parent-window-class",
        ControlId = "control-id",
        ApplicationVersion = "application-version",
        WindowsVersion = "windows-version",
        Role = "role",
        States = "states",
        Name = "name",
        Value = "value",
        Description = "description",
        Presentation = "presentation",
        IsWindowContent = "is-window-content",
        AutomationId = "automation-id",
        UiaClassName = "uia-class-name",
        Framework = "framework",
        ProviderDescription = "provider-description",
        ControlType = "control-type",
        Supports = "supports",
        Attributes = "attributes",
        Kind = "kind",
        Property = "property",
        Activity = "activity",
        ObjectId = "object-id",
        ChildId = "child-id",
        IsCurrentFocus = "is-current-focus",
        InCurrentFocusWindow = "in-current-focus-window",
        FocusInside = "focus-inside",
        WindowFocused = "window-focused",
    }

    /// A control one step from another by its place.
    OneStep {
        Parent = "parent",
        Previous = "previous",
        Next = "next",
        FirstChild = "first-child",
        LastChild = "last-child",
    }

    /// The kinds of event MSAA sends.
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
    FocusKind {
        Focus = "focus",
        Foreground = "foreground",
        MenuStart = "menu-start",
    }

    /// The property whose change a UI Automation event tells.
    Property {
        Name = "name",
        HelpText = "help-text",
        ItemStatus = "item-status",
        Value = "value",
        RangeValue = "range-value",
        ExpandState = "expand-state",
        ToggleState = "toggle-state",
        IsEnabled = "is-enabled",
    }

    /// A text of a control.
    Text {
        Name = "name",
        Value = "value",
        Description = "description",
        AutomationId = "automation-id",
        UiaClassName = "uia-class-name",
        Framework = "framework",
        ProviderDescription = "provider-description",
    }

    /// A text that is spoken: the ones a rule can change, and the ones that
    /// can be missing.
    SpokenText {
        Name = "name",
        Value = "value",
        Description = "description",
    }

    /// Whether a control is there for its content or only for layout.
    Presentation {
        Layout = "layout",
        Content = "content",
    }

    /// A control pattern of UI Automation.
    Pattern {
        Value = "value",
        Selection = "selection",
        Text = "text",
        Table = "table",
    }

    /// Something Verbatim does for a type of control.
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
    Transform {
        StripAmpersand = "strip-ampersand",
        Trim = "trim",
    }

    /// Where a rule sends the focus on.
    Redirect {
        Parent = "parent",
        ActiveChild = "active-child",
    }

    /// UI Automation's control types, by its own names.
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
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Relative {
    /// The one control at this place.
    One(OneStep),
    /// Any control above it.
    Ancestor,
    /// Any of its children.
    Child,
}

impl Relative {
    /// Its name in a rule file.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::One(step) => step.name(),
            Self::Ancestor => "ancestor",
            Self::Child => "child",
        }
    }
}

impl Vocabulary for Relative {
    fn named(name: &str) -> Option<Self> {
        match name {
            "ancestor" => Some(Self::Ancestor),
            "child" => Some(Self::Child),
            _ => OneStep::named(name).map(Self::One),
        }
    }

    fn names() -> Vec<String> {
        let mut names = OneStep::names();
        names.extend([
            Self::Ancestor.name().to_owned(),
            Self::Child.name().to_owned(),
        ]);
        names
    }
}

/// What one fact belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FactOf {
    /// The window, which any rule may use.
    Window,
    /// A control, in both backends.
    Control,
    /// A control in UI Automation alone.
    UiaControl,
    /// A control in MSAA alone.
    MsaaControl,
    /// An event, in both backends.
    Event,
    /// A UI Automation event.
    UiaEvent,
    /// An MSAA event.
    MsaaEvent,
    /// An MSAA focus before it is accepted.
    Focus,
}

impl Fact {
    pub(crate) const fn of(self) -> FactOf {
        match self {
            Self::WindowClass
            | Self::RawWindowClass
            | Self::UnwrappedWindowClass
            | Self::TopLevelWindowClass
            | Self::ParentWindowClass
            | Self::ControlId
            | Self::ApplicationVersion
            | Self::WindowsVersion => FactOf::Window,
            Self::Role
            | Self::States
            | Self::Name
            | Self::Value
            | Self::Description
            | Self::Presentation
            | Self::IsWindowContent => FactOf::Control,
            Self::AutomationId
            | Self::UiaClassName
            | Self::Framework
            | Self::ProviderDescription
            | Self::ControlType
            | Self::Supports => FactOf::UiaControl,
            Self::Attributes => FactOf::MsaaControl,
            Self::Kind => FactOf::Event,
            Self::Property | Self::Activity => FactOf::UiaEvent,
            Self::ObjectId | Self::ChildId => FactOf::MsaaEvent,
            Self::IsCurrentFocus
            | Self::InCurrentFocusWindow
            | Self::FocusInside
            | Self::WindowFocused => FactOf::Focus,
        }
    }
}

impl Text {
    pub(crate) const fn fact(self) -> Fact {
        match self {
            Self::Name => Fact::Name,
            Self::Value => Fact::Value,
            Self::Description => Fact::Description,
            Self::AutomationId => Fact::AutomationId,
            Self::UiaClassName => Fact::UiaClassName,
            Self::Framework => Fact::Framework,
            Self::ProviderDescription => Fact::ProviderDescription,
        }
    }

    /// Whether only UI Automation has it.
    #[must_use]
    pub const fn is_uia_only(self) -> bool {
        matches!(self.fact().of(), FactOf::UiaControl)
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
    /// Whether testing it costs a read Verbatim would not make anyway.
    #[must_use]
    pub const fn is_read_on_demand(self) -> bool {
        matches!(self, Self::Selection | Self::Table)
    }
}

impl UiaKind {
    /// The properties whose change an event of this kind tells; none for an
    /// event that tells of no change.
    #[must_use]
    pub const fn properties(self) -> &'static [Property] {
        match self {
            Self::NameChange => &[Property::Name],
            Self::DescriptionChange => &[Property::HelpText],
            Self::ItemStatusChange => &[Property::ItemStatus],
            Self::ValueChange => &[Property::Value, Property::RangeValue],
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

/// `; did you mean "..."?` for the nearest of `known`, or nothing if none is
/// near.
pub(crate) fn near(word: &str, known: &[String]) -> String {
    let allowed = word.chars().count() / 3;
    known
        .iter()
        .map(|each| (distance(word, each), each))
        .filter(|(distance, _)| *distance <= allowed.max(1))
        .min()
        .map_or_else(String::new, |(_, each)| {
            format!("; did you mean \"{each}\"?")
        })
}

/// How many characters must be added, left out or changed to make `b` of `a`.
fn distance(a: &str, b: &str) -> usize {
    let mut row: Vec<usize> = (0..=b.chars().count()).collect();
    for (above, x) in a.chars().enumerate() {
        let mut diagonal = above;
        let mut left = above.saturating_add(1);
        let mut next = vec![left];
        for (up, y) in row.iter().skip(1).copied().zip(b.chars()) {
            let changed = diagonal.saturating_add(usize::from(x != y));
            left = changed
                .min(up.saturating_add(1))
                .min(left.saturating_add(1));
            next.push(left);
            diagonal = up;
        }
        row = next;
    }
    row.last().copied().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_near_name_is_suggested_and_a_far_one_is_not() {
        assert_eq!(distance("kitten", "sitting"), 3);
        assert_eq!(distance("", "ab"), 2);
        let known = Fact::names();
        assert_eq!(near("roll", &known), "; did you mean \"role\"?");
        assert_eq!(
            near("window-clas", &known),
            "; did you mean \"window-class\"?"
        );
        assert_eq!(near("xyzzy", &known), "");
    }

    #[test]
    fn every_focus_kind_is_sent_by_both_backends() {
        for kind in FocusKind::ALL {
            assert!(MsaaKind::named(kind.name()).is_some());
            assert!(UiaKind::named(kind.name()).is_some());
        }
    }
}
