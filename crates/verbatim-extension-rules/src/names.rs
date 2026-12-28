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

/// The facts, each below what it belongs to.
macro_rules! facts {
    ($($of:ident { $($variant:ident = $name:literal,)+ })+) => {
        names! {
            /// A fact a rule can match.
            Fact { $($($variant = $name,)+)+ }
        }

        impl Fact {
            pub(crate) const fn of(self) -> FactOf {
                match self { $($(Self::$variant)|+ => FactOf::$of,)+ }
            }
        }
    };
}

facts! {
    Window {
        WindowClass = "window-class",
        RawWindowClass = "raw-window-class",
        UnwrappedWindowClass = "unwrapped-window-class",
        TopLevelWindowClass = "top-level-window-class",
        ParentWindowClass = "parent-window-class",
        WindowControlId = "window-control-id",
        ApplicationVersion = "application-version",
        WindowsBuild = "windows-build",
    }
    Control {
        Role = "role",
        States = "states",
        Name = "name",
        Value = "value",
        Description = "description",
        Presentation = "presentation",
        IsWindowContent = "is-window-content",
        ChildCount = "child-count",
    }
    UiaControl {
        AutomationId = "automation-id",
        UiaClassName = "uia-class-name",
        Framework = "framework",
        ProviderDescription = "provider-description",
        ControlType = "control-type",
        Supports = "supports",
    }
    MsaaControl {
        Attributes = "attributes",
    }
    Event {
        Kind = "kind",
    }
    UiaEvent {
        Property = "property",
        Activity = "activity",
    }
    MsaaEvent {
        ObjectId = "object-id",
        ChildId = "child-id",
    }
    Focus {
        IsCurrentFocus = "is-current-focus",
        InCurrentFocusWindow = "in-current-focus-window",
        FocusInside = "focus-inside",
        WindowFocused = "window-focused",
    }
}

names! {
    /// What a rule is about, as the heading above it says.
    RuleKind {
        Window = "window-rules",
        Event = "event-rules",
        Control = "control-rules",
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

impl RuleKind {
    /// A rule of this kind, as a refusal names it.
    pub(crate) const fn rule(self) -> &'static str {
        match self {
            Self::Window => "window rule",
            Self::Event => "event rule",
            Self::Control => "control rule",
        }
    }

    /// The same with its article.
    pub(crate) const fn a_rule(self) -> &'static str {
        match self {
            Self::Window => "a window rule",
            Self::Event => "an event rule",
            Self::Control => "a control rule",
        }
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

impl MsaaKind {
    /// Whether `kind = "any"` covers it: only the kinds of version 1.0 are,
    /// so that an older file never refuses events its author did not know.
    pub(crate) const fn is_in_any(self) -> bool {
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
    pub(crate) const fn is_in_any(self) -> bool {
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

/// Words that NVDA, UI Automation or ARIA use, with this format's for the
/// same. A word whose letters are the same but for case, hyphens and the
/// like needs no line here.
const MEANINGS: &[(&str, &str)] = &[
    // Roles: NVDA's or UI Automation's names, then ARIA's.
    ("edit", "editable-text"),
    ("text", "static-text"),
    ("hyperlink", "link"),
    ("image", "graphic"),
    ("spinner", "spin-button"),
    ("tabitem", "tab"),
    ("textbox", "editable-text"),
    ("searchbox", "editable-text"),
    ("img", "graphic"),
    ("listbox", "list"),
    ("option", "list-item"),
    ("tablist", "tab-control"),
    ("tabpanel", "property-page"),
    ("grid", "table"),
    ("gridcell", "cell"),
    ("alertdialog", "dialog"),
    ("menuitemcheckbox", "check-menu-item"),
    ("menuitemradio", "radio-menu-item"),
    // States.
    ("unavailable", "disabled"),
    ("hidden", "invisible"),
    // Facts.
    ("classname", "uia-class-name"),
    ("windowclassname", "window-class"),
    ("uiaautomationid", "automation-id"),
    ("frameworkid", "framework"),
    ("ia2attributes", "attributes"),
    ("helptext", "description"),
    ("title", "name"),
    // Relatives.
    ("nextsibling", "next"),
    ("previoussibling", "previous"),
    ("container", "parent"),
    ("children", "child"),
    // Kinds of event.
    ("gainfocus", "focus"),
    ("itemstatus", "item-status-change"),
    ("windowopened", "window-open"),
    ("tooltipopened", "tool-tip-open"),
];

/// A word without its case and its marks, so that `CHECKBOX`, `CheckBox`
/// and `check-box` are one.
fn plain(word: &str) -> String {
    let letters = word.chars().filter(|each| each.is_alphanumeric());
    letters.flat_map(char::to_lowercase).collect()
}

/// `; did you mean "..."?` for the one of `known` that means the same, or
/// else the nearest, or else the first that `word` is the start of; nothing
/// if there is none.
pub(crate) fn near(word: &str, known: &[String]) -> String {
    let length = word.chars().count();
    let plain_word = plain(word);
    let same = known
        .iter()
        .find(|each| !plain_word.is_empty() && plain(each) == plain_word)
        .or_else(|| {
            let mut meant = MEANINGS.iter().filter(|(other, _)| *other == plain_word);
            meant.find_map(|(_, name)| known.iter().find(|each| each == name))
        });
    let nearest = known
        .iter()
        .map(|each| (distance(word, each), each))
        .filter(|(distance, _)| *distance <= (length / 3).max(1))
        .min()
        .map(|(_, each)| each);
    let begun = || {
        known
            .iter()
            .find(|each| length > 2 && each.starts_with(word))
    };
    same.or(nearest)
        .or_else(begun)
        .map_or_else(String::new, |each| format!("; did you mean \"{each}\"?"))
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
        // The skeleton's `edit-bar` begins so too, but comes later.
        let roles = crate::planned::RoleName::names();
        assert_eq!(near("edit", &roles), "; did you mean \"editable-text\"?");
    }

    #[test]
    fn every_focus_kind_is_sent_by_both_backends() {
        for kind in FocusKind::ALL {
            assert!(MsaaKind::named(kind.name()).is_some());
            assert!(UiaKind::named(kind.name()).is_some());
        }
    }
}
