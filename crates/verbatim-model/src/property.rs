//! The property table: every property a reader reads for Core, declared
//! once, in one line of `property/table.rs`, with its name, its type and which
//! APIs can read it (ADR 0003, "Properties, event kinds and requests"). How each API reads a property
//! is the readers' (`verbatim-reader-rules-rewrite`'s `api_reads`), which
//! the compiler holds to agree with this table's `apis`.
//!
//! A read names a set of properties fixed at compile time, a struct with one
//! typed field per property, which `verbatim-protocol`'s `property_set!`
//! declares from the types in [`props`]. Extensions name entries of the same
//! table at run time ([`PropertyId::named`]).

mod table;
mod value;

use serde::{Deserialize, Serialize};

pub use crate::objects::RuntimeId;

pub use table::{PROPERTIES, PropertyId, props};
pub use value::{Attribute, Attributes, Number, PropertyValue};

impl PropertyId {
    /// The property whose entry is named `name`, as an extension names it
    /// at run time; `None` for a name the table does not declare.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        PROPERTIES
            .iter()
            .find(|entry| entry.name == name)
            .map(|entry| entry.id)
    }
}

/// The type of a property's value.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ValueKind {
    /// A string.
    Text,
    /// A [`Role`](crate::tree::Role).
    Role,
    /// A [`StateSet`](crate::tree::StateSet).
    States,
    /// A count or a one-based position.
    Count,
    /// A whole number that is a name rather than a count, such as a control
    /// type or a control id.
    Integer,
    /// Yes or no.
    Flag,
    /// A [`Rect`](crate::tree::Rect).
    Rect,
    /// A [`WindowHandle`](crate::event::WindowHandle).
    Window,
    /// A [`Pid`](crate::event::Pid).
    Process,
    /// A [`RuntimeId`].
    RuntimeId,
    /// Several of them.
    RuntimeIds,
    /// A [`LiveSetting`](crate::LiveSetting).
    LiveSetting,
    /// A [`Number`].
    Number,
    /// A [`CellPosition`](crate::tree::CellPosition).
    Cell,
    /// A [`TableCounts`](crate::tree::TableCounts).
    TableCounts,
    /// A [`HeldIds`](crate::objects::HeldIds).
    MsaaAddress,
    /// A [`Probe`](crate::objects::Probe).
    Probe,
    /// `IAccessible2`'s attributes.
    Attributes,
}

/// Which APIs can read a property: a name-level fact, by which a read is
/// typed by the API of the node it asks ([`PropertyEntry::apis`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PropertyApis {
    /// How UI Automation reads it, `None` when it does not.
    pub uia: Option<UiaBy>,
    /// MSAA reads it.
    pub msaa: bool,
    /// `IAccessible2` reads it.
    pub ia2: bool,
}

/// How UI Automation reads a property.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum UiaBy {
    /// From an element's cache and the windows' own facts alone, with no call
    /// into the application, so that an event's tell can carry it.
    Cache,
    /// By a rule of its own, which may call into the application.
    Rule,
}

impl PropertyApis {
    /// UI Automation, by a rule of its own, and MSAA.
    pub const UIA_RULE_AND_MSAA: Self = Self {
        uia: Some(UiaBy::Rule),
        ..Self::UIA_AND_MSAA
    };
    /// UI Automation alone, by a rule of its own.
    pub const UIA_RULE: Self = Self {
        uia: Some(UiaBy::Rule),
        ..Self::UIA
    };
    /// UI Automation, from the cache, and MSAA.
    pub const UIA_AND_MSAA: Self = Self {
        uia: Some(UiaBy::Cache),
        msaa: true,
        ia2: false,
    };
    /// UI Automation alone, from the cache.
    pub const UIA: Self = Self {
        uia: Some(UiaBy::Cache),
        msaa: false,
        ia2: false,
    };
    /// `IAccessible2` alone.
    pub const IA2: Self = Self {
        uia: None,
        msaa: false,
        ia2: true,
    };
    /// MSAA alone.
    pub const MSAA: Self = Self {
        uia: None,
        msaa: true,
        ia2: false,
    };
}

/// One property's entry: everything about it, declared in one place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PropertyEntry {
    /// The property.
    pub id: PropertyId,
    /// Its name, as an extension names it.
    pub name: &'static str,
    /// The type of its value.
    pub kind: ValueKind,
    /// Which APIs can read it.
    pub apis: PropertyApis,
    /// The setting that switches it, `None` for one every read that names
    /// it takes: a read leaves it out while its setting is off.
    pub detail: Option<NodeDetail>,
}

/// A node detail a setting switches: a read leaves out the properties of
/// one whose setting is off, so its call is not made.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum NodeDetail {
    /// The description.
    Description,
    /// The keyboard shortcut.
    KeyboardShortcut,
    /// The position in the set and the set's size.
    Position,
    /// The nesting level.
    Level,
    /// A table cell's row and column.
    Cell,
}

impl NodeDetail {
    /// Every detail, in declaration order.
    pub const ALL: [Self; 5] = [
        Self::Description,
        Self::KeyboardShortcut,
        Self::Position,
        Self::Level,
        Self::Cell,
    ];

    const fn bit(self) -> u8 {
        match self {
            Self::Description => 1 << 0,
            Self::KeyboardShortcut => 1 << 1,
            Self::Position => 1 << 2,
            Self::Level => 1 << 3,
            Self::Cell => 1 << 4,
        }
    }
}

/// A set of [`NodeDetail`]s, stored as a bitmask: the details the settings
/// ask for, from which Core builds a read's property set
/// ([`NodeDetailSet::choose`]), and the details a read's property set
/// names ([`NodeDetailSet::named_by`]), which the reader fetches.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct NodeDetailSet(u8);

impl NodeDetailSet {
    /// No detail.
    pub const NONE: Self = Self(0);
    /// Every detail.
    pub const ALL: Self = Self::of(&NodeDetail::ALL);

    /// The set of `details`.
    #[must_use]
    pub const fn of(mut details: &[NodeDetail]) -> Self {
        let mut bits = 0;
        while let [first, rest @ ..] = details {
            bits |= first.bit();
            details = rest;
        }
        Self(bits)
    }

    /// Whether `detail` is in the set.
    #[must_use]
    pub const fn contains(self, detail: NodeDetail) -> bool {
        self.0 & detail.bit() != 0
    }

    /// This set without `detail`.
    #[must_use]
    pub const fn without(self, detail: NodeDetail) -> Self {
        Self(self.0 & !detail.bit())
    }

    /// The details `set` names: each whose properties it holds one of.
    #[must_use]
    pub fn named_by(set: &[PropertyId]) -> Self {
        Self(
            set.iter()
                .filter_map(|id| id.entry().detail)
                .fold(0, |bits, detail| bits | detail.bit()),
        )
    }

    /// `base` less the properties of the details not in this set: the
    /// property set a read takes under the settings this set holds.
    #[must_use]
    pub fn choose(self, base: &[PropertyId]) -> Vec<PropertyId> {
        base.iter()
            .copied()
            .filter(|id| id.entry().detail.is_none_or(|detail| self.contains(detail)))
            .collect()
    }
}

/// One property as a type, so that a set's field has the property's value
/// type. Implemented by the markers in [`props`].
pub trait Property {
    /// The property.
    const ID: PropertyId;
    /// The type of its value.
    type Value;
    /// `value` as this property's value, `None` when it is of another
    /// type.
    fn take(value: PropertyValue) -> Option<Self::Value>;
    /// This property's value as it travels.
    fn give(value: Self::Value) -> PropertyValue;
}

/// A property UI Automation reads from its cache, as [`PropertyApis`] says of
/// its line of the table, which alone implements this.
pub trait CachedProperty: Property {}

#[cfg(test)]
mod tests;
