//! A property's value, an answer's values, and why an answer does not parse.

use std::collections::BTreeMap;

use std::fmt;

use serde::{Deserialize, Serialize};

use super::{PropertyId, ValueKind};
use crate::objects::{HeldIds, Probe, RuntimeId};
use crate::{CellPosition, LiveSetting, Pid, Rect, Role, StateSet, TableCounts, WindowHandle};

/// A number a property reads as a double, such as a range value: always
/// finite, since a message holds no other (JSON writes one as `null`). Two
/// numbers are equal when their bits are, so that a value compares with
/// itself.
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(try_from = "f64", into = "f64")]
pub struct Number(f64);

impl Number {
    /// The number `value`; `None` for one that is not finite.
    #[must_use]
    pub fn finite(value: f64) -> Option<Self> {
        value.is_finite().then_some(Self(value))
    }

    /// It, as a double.
    #[must_use]
    pub const fn get(self) -> f64 {
        self.0
    }

    /// It rounded half to even and written as a whole number, as Python's
    /// `f"{round(x)}"` writes it: a negative zero as "0".
    #[must_use]
    pub fn rounded(self) -> String {
        // Adding zero makes a negative zero positive.
        format!("{}", self.0.round_ties_even() + 0.0)
    }
}

/// A number that is not finite, which no message carries.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotFinite;

impl fmt::Display for NotFinite {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("the number is not finite")
    }
}

impl TryFrom<f64> for Number {
    type Error = NotFinite;

    fn try_from(value: f64) -> Result<Self, NotFinite> {
        Self::finite(value).ok_or(NotFinite)
    }
}

impl From<Number> for f64 {
    fn from(number: Number) -> Self {
        number.0
    }
}

impl PartialEq for Number {
    fn eq(&self, other: &Self) -> bool {
        self.0.to_bits() == other.0.to_bits()
    }
}

impl Eq for Number {}

/// The attributes an `IAccessible2` object gives of itself, by name.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attributes(pub BTreeMap<String, Attribute>);

impl Attributes {
    /// The text of the attribute `name`, none for one that is not there or is
    /// made of parts.
    #[must_use]
    pub fn text(&self, name: &str) -> Option<&str> {
        match self.0.get(name)? {
            Attribute::Text(text) => Some(text),
            Attribute::Parts(_) => None,
        }
    }
}

/// What an attribute of [`Attributes`] holds: one with parts is a variant of its
/// own, not a text to parse again (Claude, 2026-12-25).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Attribute {
    /// A text.
    Text(String),
    /// Attributes of its own, by name.
    Parts(BTreeMap<String, String>),
}

/// One property's value, as an answer carries it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PropertyValue {
    /// A string.
    Text(String),
    /// A role.
    Role(Role),
    /// States.
    States(StateSet),
    /// A count or one-based position.
    Count(u32),
    /// A whole number that names a thing.
    Integer(i32),
    /// Yes or no.
    Flag(bool),
    /// A rectangle.
    Rect(Rect),
    /// A window.
    Window(WindowHandle),
    /// A process.
    Process(Pid),
    /// A runtime id.
    RuntimeId(RuntimeId),
    /// Several runtime ids.
    RuntimeIds(Vec<RuntimeId>),
    /// How urgent a live region is.
    LiveSetting(LiveSetting),
    /// A number.
    Number(Number),
    /// A grid cell's place.
    Cell(CellPosition),
    /// A table's counts.
    TableCounts(TableCounts),
    /// The MSAA ids an object was reached at, and the child id it is held
    /// by.
    MsaaAddress(HeldIds),
    /// A window's provider probe.
    Probe(Probe),
    /// `IAccessible2`'s attributes.
    Attributes(Attributes),
}

impl PropertyValue {
    /// The type of this value.
    #[must_use]
    pub const fn kind(&self) -> ValueKind {
        match self {
            Self::Text(_) => ValueKind::Text,
            Self::Role(_) => ValueKind::Role,
            Self::States(_) => ValueKind::States,
            Self::Count(_) => ValueKind::Count,
            Self::Integer(_) => ValueKind::Integer,
            Self::Flag(_) => ValueKind::Flag,
            Self::Rect(_) => ValueKind::Rect,
            Self::Window(_) => ValueKind::Window,
            Self::Process(_) => ValueKind::Process,
            Self::RuntimeId(_) => ValueKind::RuntimeId,
            Self::RuntimeIds(_) => ValueKind::RuntimeIds,
            Self::LiveSetting(_) => ValueKind::LiveSetting,
            Self::Number(_) => ValueKind::Number,
            Self::Cell(_) => ValueKind::Cell,
            Self::TableCounts(_) => ValueKind::TableCounts,
            Self::MsaaAddress(_) => ValueKind::MsaaAddress,
            Self::Probe(_) => ValueKind::Probe,
            Self::Attributes(_) => ValueKind::Attributes,
        }
    }
}

/// One property as an answer gives it: its value, or `None` when the
/// object has none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PropertyAnswer {
    /// The property.
    pub id: PropertyId,
    /// Its value, `None` when the object has none.
    pub value: Option<PropertyValue>,
}

/// The properties a reader read, as they travel: each property the read
/// named, once.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct PropertyValues(pub Vec<PropertyAnswer>);

impl PropertyValues {
    /// The answer for `id`, `None` when the read did not name it.
    #[must_use]
    pub fn answer(&self, id: PropertyId) -> Option<&PropertyAnswer> {
        self.0.iter().find(|answer| answer.id == id)
    }
}

/// Why [`PropertyValues`] are not the answer to a set's read: the reader
/// broke the protocol.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetMismatch {
    /// A property of the set has no answer.
    Missing(PropertyId),
    /// A property has more than one answer.
    Repeated(PropertyId),
    /// A property the set does not name was answered.
    Unasked(PropertyId),
    /// A property's value is not of its declared type.
    WrongKind {
        /// The property.
        id: PropertyId,
        /// The type its value had.
        found: ValueKind,
    },
}

impl fmt::Display for SetMismatch {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Missing(id) => write!(formatter, "no answer for {}", id.entry().name),
            Self::Repeated(id) => write!(formatter, "two answers for {}", id.entry().name),
            Self::Unasked(id) => write!(formatter, "an answer for {}, not asked", id.entry().name),
            Self::WrongKind { id, found } => write!(
                formatter,
                "{} answered as {found:?}, declared {:?}",
                id.entry().name,
                id.entry().kind
            ),
        }
    }
}

impl std::error::Error for SetMismatch {}
