//! The property table: every property a reader reads for Core, declared
//! once, in one line of `property/table.rs`, with its name, its type and which
//! APIs can read it (ADR 0003, "Properties, event kinds and requests"). How an API
//! reads one is said in `verbatim-windows-calls`'s `property_rows` where it is plain, and
//! else in the readers' rules (`verbatim-reader-rules`'s `facts`), which
//! the compiler asks for each property and holds to agree with this table's `apis`.
//!
//! A read names a set of properties fixed at compile time, a struct with one
//! typed field per property, which `verbatim-protocol`'s `property_set!`
//! declares from the types in [`props`]. Extensions name entries of the same
//! table at run time ([`PropertyId::named`]).

mod table;
mod value;

use serde::{Deserialize, Serialize};

pub use crate::objects::RuntimeId;

pub use table::{PROPERTIES, Plain, PropertyId, props};
pub use value::{Attribute, Attributes, HeaderText, Number, PropertyValue};

impl PropertyId {
    /// Whether it is `other`, for a check made as a crate compiles.
    #[must_use]
    #[expect(
        clippy::as_conversions,
        reason = "a derived comparison is not const, and an id's number is its place"
    )]
    pub const fn is(self, other: Self) -> bool {
        self as u8 == other as u8
    }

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

/// The properties that a node's identity is read from, asked beside any other.
pub const OF_IDENTITY: [PropertyId; 3] = [
    PropertyId::RuntimeId,
    PropertyId::MsaaAddress,
    PropertyId::Ia2UniqueId,
];

/// A property that is none of [`OF_IDENTITY`], which each read of a node asks already:
/// a set that named one would ask it twice, and no answer would be right.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct BesideIdentity(PropertyId);

impl BesideIdentity {
    /// The property `P`. One of an identity does not compile:
    ///
    /// ```compile_fail,E0080
    /// use verbatim_model::property::{BesideIdentity, props};
    ///
    /// let _ = BesideIdentity::of::<props::RuntimeId>();
    /// ```
    #[must_use]
    pub const fn of<P: Property>() -> Self {
        const {
            let [runtime_id, address, unique_id] = OF_IDENTITY;
            assert!(
                !P::ID.is(runtime_id) && !P::ID.is(address) && !P::ID.is(unique_id),
                "a node's identity is read already"
            );
        }
        Self(P::ID)
    }

    /// It.
    #[must_use]
    pub const fn id(self) -> PropertyId {
        self.0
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
    /// A [`RawWindow`](crate::window::RawWindow).
    RawWindow,
    /// The [`HeaderText`]s of a cell.
    HeaderTexts,
    /// A [`ProgramVersion`](crate::ProgramVersion).
    Version,
}

impl ValueKind {
    /// Whether it is `other`, for a check made as a crate compiles.
    #[must_use]
    #[expect(
        clippy::as_conversions,
        reason = "a derived comparison is not const, and a kind's number is its place"
    )]
    pub const fn is(self, other: Self) -> bool {
        self as u8 == other as u8
    }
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

/// One property's entry: its name, the type of its value and which APIs read it.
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
