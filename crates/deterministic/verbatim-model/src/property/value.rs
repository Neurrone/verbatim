//! A property's value.

use std::collections::BTreeMap;

use std::fmt;

use serde::{Deserialize, Serialize};

use super::ValueKind;
use crate::objects::{HeldIds, Probe, RuntimeId};
use crate::window::RawWindow;
use crate::{
    CellPosition, LiveSetting, Pid, ProgramVersion, Rect, Role, StateSet, TableCounts, WindowHandle,
};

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

/// What a cell's header has for a text, apart, so that a rule can judge the header
/// before Core joins what is said of it: NVDA's `makeTextInfo` of the whole object
/// (`nvda/source/NVDAObjects/UIA/__init__.py` 2257 to 2264).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum HeaderText {
    /// All the text of its text pattern.
    Whole(String),
    /// Of one with no text pattern, what its text is made of
    /// (`nvda/source/NVDAObjects/__init__.py` 1450 to 1463), blank or not, and the
    /// class that a rule knows it by.
    Parts {
        /// Its name.
        name: Option<String>,
        /// Its value, none for an item of File Explorer's, which repeats its name
        /// there.
        value: Option<String>,
        /// Its description.
        description: Option<String>,
        /// The class name that UI Automation gives.
        class_name: Option<String>,
    },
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
    /// What Windows tells of a window that a rule can name.
    RawWindow(RawWindow),
    /// What each of a cell's headers has for a text.
    HeaderTexts(Vec<HeaderText>),
    /// A program's version.
    Version(ProgramVersion),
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
            Self::RawWindow(_) => ValueKind::RawWindow,
            Self::HeaderTexts(_) => ValueKind::HeaderTexts,
            Self::Version(_) => ValueKind::Version,
        }
    }
}
