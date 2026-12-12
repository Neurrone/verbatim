//! How each API reads each property: the readers' half of the property
//! table (`verbatim_model::property`), declared as exhaustive matches over
//! [`PropertyId`], so a new property names its reads here or does not
//! compile, and held by a check made as the crate compiles to agree with
//! each entry's `apis`: a property an API reads has that API's read here,
//! and one it does not has none.
//!
//! A typed property ([`UiaProperty`], [`MsaaProperty`]) is made only from
//! an id whose entry names its API, so its read here is always there; the
//! lookup by one ([`uia_read`], [`msaa_read`]) is still an `Option`, and its
//! `None`, which the compile-time check rules out, is the one defect arm of
//! each API.

use verbatim_model::DEFECT_TARGET;
use verbatim_model::property::{PROPERTIES, PropertyId, ValueKind};
use verbatim_protocol::peer::{MsaaProperty, UiaProperty};
use verbatim_windows_calls::api::uia::UiaPropertyId;

use crate::values::uia;

/// How UI Automation reads a property: the properties cached for it, by
/// their UI Automation property ids, and how their values become the
/// property's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct UiaRead {
    /// The UI Automation property ids cached, in the order the conversion
    /// reads them: none for the runtime id, which is a call of its own.
    pub cached: &'static [UiaPropertyId],
    /// How the cached values become the property's value.
    pub conversion: UiaConversion,
}

/// How cached UI Automation values become a property's value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UiaConversion {
    /// The one string, absent when empty.
    Text,
    /// The first of the strings that is not empty.
    FirstText,
    /// The access key, else the accelerator key.
    Shortcut,
    /// As [`Self::Shortcut`], of an element whose role is a list; absent
    /// for any other.
    ListShortcut,
    /// The control type mapped to a [`verbatim_model::Role`].
    ControlTypeToRole,
    /// The state properties and pattern availabilities mapped to a
    /// [`verbatim_model::StateSet`].
    States,
    /// The one integer, absent when zero, as a count.
    Count,
    /// The one boolean.
    Flag,
    /// The bounding rectangle.
    Rect,
    /// The native window handle, absent when zero.
    Window,
    /// The process id.
    Process,
    /// The runtime id, read by a call of its own, never from the cache,
    /// since UI Automation answers it live.
    RuntimeId,
    /// The one double.
    Number,
    /// The grid item's row and column, made one-based.
    Cell,
    /// The grid's row and column counts.
    TableCounts,
    /// Read through the text pattern when the cached availability says
    /// it has one, absent otherwise: the selection's text when it is not
    /// empty, else the line at the caret, else the first line.
    TextSummary,
    /// A combo box's control type with no `Value` pattern, or a list whose
    /// class name holds `LoopingSelector`.
    ValueFromSelection,
    /// Absent unless the text pattern is available or the automation id
    /// is `SearchTextBox` or `TextBox`; then whether the controller-for
    /// relation names any element.
    Suggestions,
    /// The class name of the native window handle's window, else of the
    /// nearest ancestor's window the reader knows, by `GetClassName`.
    NearestWindowClass,
    /// NVDA's test for a classic .NET Framework Windows Forms combo box:
    /// a combo box's control type, framework `WinForm`, its window's class
    /// normalized to `COMBOBOX`, a provider description naming
    /// `System.Windows.Forms, Version=4.0.0.0`, the `Value` pattern and no
    /// `Selection` pattern; then its window's `GetComboBoxInfo` list.
    WinFormsComboBoxList,
    /// The automation id of the element's raw-view parent, read by a step
    /// to the parent and its live `AutomationId`, absent when empty, never
    /// from the element's own cache.
    ParentAutomationId,
    /// Whether the native window handle's window, else the nearest
    /// ancestor's window the reader knows, is visible, by
    /// `IsWindowVisible`.
    NearestWindowShown,
    /// Whether both booleans, the control and the content element's, are
    /// true.
    ControlAndContent,
}

impl UiaConversion {
    /// The kind of value it gives, which its entry's kind must be.
    #[must_use]
    pub const fn gives(self) -> ValueKind {
        match self {
            Self::Text
            | Self::FirstText
            | Self::Shortcut
            | Self::ListShortcut
            | Self::NearestWindowClass
            | Self::ParentAutomationId => ValueKind::Text,
            Self::ControlTypeToRole => ValueKind::Role,
            Self::States => ValueKind::States,
            Self::Count => ValueKind::Count,
            Self::Flag
            | Self::ValueFromSelection
            | Self::Suggestions
            | Self::NearestWindowShown
            | Self::ControlAndContent => ValueKind::Flag,
            Self::Rect => ValueKind::Rect,
            Self::Window | Self::WinFormsComboBoxList => ValueKind::Window,
            Self::Process => ValueKind::Process,
            Self::RuntimeId => ValueKind::RuntimeId,
            Self::Number => ValueKind::Number,
            Self::Cell => ValueKind::Cell,
            Self::TableCounts => ValueKind::TableCounts,
            Self::TextSummary => ValueKind::TextSummary,
        }
    }

    /// Whether the read can find no value while its element is there:
    /// false for a read of the nearest window's facts from Windows, absent
    /// only when that window is gone (`docs/design/rewrite/scenarios.md`,
    /// "How each supported cell is tested").
    #[must_use]
    pub const fn can_miss(self) -> bool {
        !matches!(self, Self::NearestWindowClass | Self::NearestWindowShown)
    }
}

/// How MSAA reads a property: an `IAccessible` call, or a read of the
/// window the object is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MsaaRead {
    /// `accName`.
    Name,
    /// `accRole`, mapped to a [`verbatim_model::Role`].
    Role,
    /// `accValue`.
    Value,
    /// `accState`, mapped to a [`verbatim_model::StateSet`].
    State,
    /// `accDescription`.
    Description,
    /// `accKeyboardShortcut`.
    KeyboardShortcut,
    /// `accKeyboardShortcut` of an object whose role is a list, its role
    /// read first; absent for any other.
    ListShortcut,
    /// `accChildCount` of a generic client, its role read first; absent for
    /// any other object.
    ClientChildCount,
    /// `accLocation`.
    Location,
    /// A fact of the window the object is in, read from the window alone,
    /// so that it needs no object.
    OfWindow(WindowRead),
    /// The text of an edit control's window, by its messages: the
    /// selection's text when it is not empty, else the line at the caret.
    TextSummary,
    /// A `SysTreeView32` item's children, counted by the control's
    /// messages from its first child (`TVGN_CHILD`) through each next
    /// sibling (`TVGN_NEXT`); absent for any other object.
    TreeViewChildCount,
    /// Whether the object or an ancestor up to the desktop has the focused
    /// state, by `accState` up the `accParent` chain.
    FocusedWithin,
    /// The ids the object was reached at, with the child id it is held by:
    /// no call.
    Address,
    /// A part of an item's place among its siblings and its level, for the
    /// classes NVDA gives one: a list view's item and a tree view's item.
    Place(PlacePart),
}

/// A part of an MSAA item's place ([`MsaaRead::Place`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PlacePart {
    /// Its place among its siblings, from 1.
    Index,
    /// How many siblings it has, itself included.
    Total,
    /// Its level in a tree, from 1.
    Level,
}

/// A fact of an object's window that MSAA reads ([`MsaaRead::OfWindow`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WindowRead {
    /// The window the object is in, from `WindowFromAccessibleObject`.
    Handle,
    /// The window's process.
    Process,
    /// The window's class name.
    Class,
    /// Whether the window is visible, by `IsWindowVisible`.
    Shown,
    /// Whether the window has a system menu, by its style's `WS_SYSMENU`.
    SystemMenu,
    /// The window's provider probe, with its start.
    Provider,
}

impl MsaaRead {
    /// The kind of value it gives, which its entry's kind must be.
    #[must_use]
    pub const fn gives(self) -> ValueKind {
        match self {
            Self::Name
            | Self::Value
            | Self::Description
            | Self::KeyboardShortcut
            | Self::ListShortcut
            | Self::OfWindow(WindowRead::Class) => ValueKind::Text,
            Self::Role => ValueKind::Role,
            Self::State => ValueKind::States,
            Self::Location => ValueKind::Rect,
            Self::OfWindow(WindowRead::Handle) => ValueKind::Window,
            Self::OfWindow(WindowRead::Process) => ValueKind::Process,
            Self::OfWindow(WindowRead::Shown | WindowRead::SystemMenu) | Self::FocusedWithin => {
                ValueKind::Flag
            }
            Self::OfWindow(WindowRead::Provider) => ValueKind::Probe,
            Self::TextSummary => ValueKind::TextSummary,
            Self::TreeViewChildCount | Self::ClientChildCount | Self::Place(_) => ValueKind::Count,
            Self::Address => ValueKind::MsaaAddress,
        }
    }

    /// Whether the read can find no value while its object is there: false
    /// for a read of the object's window from Windows or of the ids it was
    /// reached at, so that each is absent only when its object or window is
    /// gone (`docs/design/rewrite/scenarios.md`, "How each supported cell
    /// is tested"). The provider probe can miss: its window may not answer
    /// in time.
    #[must_use]
    pub const fn can_miss(self) -> bool {
        !matches!(
            self,
            Self::OfWindow(
                WindowRead::Handle | WindowRead::Class | WindowRead::Shown | WindowRead::SystemMenu
            ) | Self::Address
        )
    }

    /// Whether the read is a call to the object itself, so that it fails as
    /// every such call does once the object has gone: false for a read of
    /// its window from Windows, of the ids it was reached at, or by its
    /// window's messages.
    #[must_use]
    pub const fn calls_the_object(self) -> bool {
        !matches!(
            self,
            Self::OfWindow(_) | Self::Address | Self::TextSummary | Self::TreeViewChildCount
        )
    }
}

/// How `IAccessible2` reads a property. Empty until `IAccessible2` is read
/// (milestone M7).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Ia2Read {}

/// How UI Automation reads `id`, `None` when it does not: exhaustive, so
/// a new property names its read here.
#[must_use]
pub const fn uia(id: PropertyId) -> Option<UiaRead> {
    let (cached, conversion): (&'static [UiaPropertyId], UiaConversion) = match id {
        PropertyId::Name => (&[uia::NAME], UiaConversion::Text),
        PropertyId::Role => (&[uia::CONTROL_TYPE], UiaConversion::ControlTypeToRole),
        PropertyId::Value => (&[uia::VALUE], UiaConversion::Text),
        PropertyId::States => (
            &[
                uia::HAS_KEYBOARD_FOCUS,
                uia::IS_KEYBOARD_FOCUSABLE,
                uia::IS_ENABLED,
                uia::TOGGLE_STATE,
                uia::EXPAND_STATE,
                uia::IS_SELECTED,
                uia::IS_PASSWORD,
                uia::IS_REQUIRED,
                uia::IS_DATA_VALID,
                uia::VALUE_IS_READ_ONLY,
            ],
            UiaConversion::States,
        ),
        PropertyId::Description => (
            &[uia::FULL_DESCRIPTION, uia::HELP_TEXT],
            UiaConversion::FirstText,
        ),
        PropertyId::KeyboardShortcut => (
            &[uia::ACCESS_KEY, uia::ACCELERATOR_KEY],
            UiaConversion::Shortcut,
        ),
        PropertyId::PositionInSet => (&[uia::POSITION_IN_SET], UiaConversion::Count),
        PropertyId::SetSize => (&[uia::SIZE_OF_SET], UiaConversion::Count),
        PropertyId::Level => (&[uia::LEVEL], UiaConversion::Count),
        PropertyId::Rect => (&[uia::BOUNDING_RECTANGLE], UiaConversion::Rect),
        PropertyId::ClassName => (&[uia::CLASS_NAME], UiaConversion::Text),
        PropertyId::AutomationId => (&[uia::AUTOMATION_ID], UiaConversion::Text),
        PropertyId::NativeWindow => (&[uia::NATIVE_WINDOW], UiaConversion::Window),
        PropertyId::Process => (&[uia::PROCESS_ID], UiaConversion::Process),
        PropertyId::RuntimeId => (&[], UiaConversion::RuntimeId),
        PropertyId::HasKeyboardFocus => (&[uia::HAS_KEYBOARD_FOCUS], UiaConversion::Flag),
        PropertyId::HasTextPattern => (&[uia::HAS_TEXT], UiaConversion::Flag),
        PropertyId::RangeValue => (&[uia::RANGE_VALUE], UiaConversion::Number),
        PropertyId::Cell => (
            &[uia::GRID_ITEM_ROW, uia::GRID_ITEM_COLUMN],
            UiaConversion::Cell,
        ),
        PropertyId::TableCounts => (
            &[uia::GRID_ROW_COUNT, uia::GRID_COLUMN_COUNT],
            UiaConversion::TableCounts,
        ),
        PropertyId::TextSummary => (&[uia::HAS_TEXT], UiaConversion::TextSummary),
        PropertyId::ValueFromSelection => (
            &[
                uia::CONTROL_TYPE,
                uia::CLASS_NAME,
                uia::IS_VALUE_PATTERN_AVAILABLE,
            ],
            UiaConversion::ValueFromSelection,
        ),
        PropertyId::Suggestions => (
            &[uia::HAS_TEXT, uia::AUTOMATION_ID, uia::CONTROLLER_FOR],
            UiaConversion::Suggestions,
        ),
        PropertyId::HasValuePattern => (&[uia::IS_VALUE_PATTERN_AVAILABLE], UiaConversion::Flag),
        PropertyId::WindowClass => (&[uia::NATIVE_WINDOW], UiaConversion::NearestWindowClass),
        PropertyId::ComboBoxList => (
            &[
                uia::CONTROL_TYPE,
                uia::FRAMEWORK_ID,
                uia::NATIVE_WINDOW,
                uia::PROVIDER_DESCRIPTION,
                uia::IS_VALUE_PATTERN_AVAILABLE,
                uia::IS_SELECTION_PATTERN_AVAILABLE,
            ],
            UiaConversion::WinFormsComboBoxList,
        ),
        // Read by a call to the parent, never from the element's cache.
        PropertyId::ParentAutomationId => {
            (&[uia::AUTOMATION_ID], UiaConversion::ParentAutomationId)
        }
        PropertyId::WindowShown => (&[uia::NATIVE_WINDOW], UiaConversion::NearestWindowShown),
        PropertyId::IsContent => (
            &[uia::IS_CONTROL_ELEMENT, uia::IS_CONTENT_ELEMENT],
            UiaConversion::ControlAndContent,
        ),
        PropertyId::ListShortcut => (
            &[uia::ACCESS_KEY, uia::ACCELERATOR_KEY, uia::CONTROL_TYPE],
            UiaConversion::ListShortcut,
        ),
        PropertyId::ChildCount
        | PropertyId::FocusedWithin
        | PropertyId::MsaaAddress
        | PropertyId::SystemMenu
        | PropertyId::UiaProvider
        | PropertyId::ClientChildCount => return None,
    };
    Some(UiaRead { cached, conversion })
}

/// How MSAA reads `id`, `None` when it does not: exhaustive, so a new
/// property names its read here.
#[must_use]
pub const fn msaa(id: PropertyId) -> Option<MsaaRead> {
    Some(match id {
        PropertyId::Name => MsaaRead::Name,
        PropertyId::Role => MsaaRead::Role,
        PropertyId::Value => MsaaRead::Value,
        PropertyId::States => MsaaRead::State,
        PropertyId::Description => MsaaRead::Description,
        PropertyId::KeyboardShortcut => MsaaRead::KeyboardShortcut,
        PropertyId::PositionInSet => MsaaRead::Place(PlacePart::Index),
        PropertyId::SetSize => MsaaRead::Place(PlacePart::Total),
        PropertyId::Level => MsaaRead::Place(PlacePart::Level),
        PropertyId::Rect => MsaaRead::Location,
        PropertyId::ClassName | PropertyId::WindowClass => MsaaRead::OfWindow(WindowRead::Class),
        PropertyId::NativeWindow => MsaaRead::OfWindow(WindowRead::Handle),
        PropertyId::Process => MsaaRead::OfWindow(WindowRead::Process),
        PropertyId::TextSummary => MsaaRead::TextSummary,
        PropertyId::ChildCount => MsaaRead::TreeViewChildCount,
        PropertyId::FocusedWithin => MsaaRead::FocusedWithin,
        PropertyId::MsaaAddress => MsaaRead::Address,
        PropertyId::WindowShown => MsaaRead::OfWindow(WindowRead::Shown),
        PropertyId::SystemMenu => MsaaRead::OfWindow(WindowRead::SystemMenu),
        PropertyId::UiaProvider => MsaaRead::OfWindow(WindowRead::Provider),
        PropertyId::ClientChildCount => MsaaRead::ClientChildCount,
        PropertyId::ListShortcut => MsaaRead::ListShortcut,
        PropertyId::AutomationId
        | PropertyId::RuntimeId
        | PropertyId::HasKeyboardFocus
        | PropertyId::HasTextPattern
        | PropertyId::RangeValue
        | PropertyId::Cell
        | PropertyId::TableCounts
        | PropertyId::ValueFromSelection
        | PropertyId::Suggestions
        | PropertyId::HasValuePattern
        | PropertyId::ComboBoxList
        | PropertyId::ParentAutomationId
        | PropertyId::IsContent => return None,
    })
}

/// How `IAccessible2` reads `id`: none yet, as [`Ia2Read`] has no variant.
#[must_use]
pub const fn ia2(id: PropertyId) -> Option<Ia2Read> {
    let _ = id;
    None
}

// Each API's reads agree with the table's `apis`: an API reads a property
// exactly when its entry names it.
const _: () = {
    let mut rest = PROPERTIES;
    while let [entry, after @ ..] = rest {
        assert!(uia(entry.id).is_some() == entry.apis.uia);
        assert!(msaa(entry.id).is_some() == entry.apis.msaa);
        assert!(ia2(entry.id).is_some() == entry.apis.ia2);
        rest = after;
    }
};

/// How UI Automation reads `property`. Its `None` is a defect arm: a
/// [`UiaProperty`] is made only from an id whose entry names UI
/// Automation, and the check above holds [`uia`] to agree, so it is logged
/// on the defect target and the property is not read.
#[must_use]
pub fn uia_read(property: UiaProperty) -> Option<UiaRead> {
    let read = uia(property.id());
    if read.is_none() {
        tracing::error!(target: DEFECT_TARGET, id = ?property.id(),
            "a UI Automation property has no UI Automation read");
    }
    read
}

/// How MSAA reads `property`. Its `None` is a defect arm, as
/// [`uia_read`]'s is.
#[must_use]
pub fn msaa_read(property: MsaaProperty) -> Option<MsaaRead> {
    let read = msaa(property.id());
    if read.is_none() {
        tracing::error!(target: DEFECT_TARGET, id = ?property.id(),
            "an MSAA property has no MSAA read");
    }
    read
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each entry's kind is the kind each of its reads gives, so that no
    /// answer for it is malformed by the table itself.
    #[test]
    fn every_entry_is_of_the_kind_its_reads_give() {
        let mismatched: Vec<_> = PROPERTIES
            .iter()
            .filter(|entry| {
                let of_uia =
                    uia(entry.id).is_some_and(|read| read.conversion.gives() != entry.kind);
                let of_msaa = msaa(entry.id).is_some_and(|read| read.gives() != entry.kind);
                of_uia || of_msaa
            })
            .map(|entry| entry.name)
            .collect();
        assert_eq!(mismatched, [""; 0]);
    }

    /// Only the runtime id, a call of its own, caches nothing.
    #[test]
    fn only_the_runtime_id_caches_nothing() {
        for entry in PROPERTIES {
            if let Some(read) = uia(entry.id) {
                let live = read.conversion == UiaConversion::RuntimeId;
                assert_eq!(read.cached.is_empty(), live, "{}", entry.name);
            }
        }
    }
}
