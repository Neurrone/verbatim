//! A window's class name, as messages carry it and Core and the readers
//! judge it. NVDA's rules over class names are
//! `verbatim-window-classes`'.

use serde::{Deserialize, Serialize};

/// A window's class, parsed at the reader: Windows' empty name, or a read
/// that failed, is `Unnamed`, never an empty string.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Class {
    /// The class of this name.
    Named(NonEmptyString),
    /// Windows gave no name.
    Unnamed,
}

impl Class {
    /// The class Windows names `name`, `Unnamed` when it is empty.
    #[must_use]
    pub fn of(name: impl Into<String>) -> Self {
        NonEmptyString::new(name.into()).map_or(Self::Unnamed, Self::Named)
    }

    /// Its name, `None` when it has none.
    #[must_use]
    pub fn name(&self) -> Option<&str> {
        match self {
            Self::Named(name) => Some(name.as_str()),
            Self::Unnamed => None,
        }
    }

    /// Its name as text that has no variant for a missing one, such as a
    /// property's: empty when it has none.
    #[must_use]
    pub fn into_text(self) -> String {
        match self {
            Self::Named(name) => name.into(),
            Self::Unnamed => String::new(),
        }
    }

    /// Whether its name is `name`.
    #[must_use]
    pub fn is(&self, name: &str) -> bool {
        self.name() == Some(name)
    }
}

/// A string that is never empty; on the wire a string, whose empty form
/// does not decode.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct NonEmptyString(String);

impl NonEmptyString {
    /// `text`, `None` when it is empty.
    #[must_use]
    pub fn new(text: String) -> Option<Self> {
        (!text.is_empty()).then_some(Self(text))
    }

    /// The text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for NonEmptyString {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        Self::new(text).ok_or("an empty string where one is required")
    }
}

impl From<NonEmptyString> for String {
    fn from(text: NonEmptyString) -> Self {
        text.0
    }
}
