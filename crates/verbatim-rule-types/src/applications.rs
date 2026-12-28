//! The programs a module is for.

use std::fmt;

use serde::{Deserialize, Serialize};
use verbatim_model::class::NonEmptyString;

use crate::list::OneOrMore;

/// The programs a module is for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Applications {
    /// Every one.
    Any,
    /// These.
    Programs {
        /// Their names.
        names: OneOrMore<ProgramName>,
        /// Whether Verbatim stays silent in them.
        sleep_mode: bool,
    },
}

/// A program's name without `.exe` or `.bin`, in lower case, since letters'
/// case does not count.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "NonEmptyString")]
pub struct ProgramName(NonEmptyString);

/// Why a text is no program's name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoProgramName {
    /// It is empty.
    Empty,
    /// It has the ending of the program's file.
    HasEnding,
    /// It is `any`, which stands for every program.
    IsAny,
}

impl ProgramName {
    /// The program `name` names, whatever its case.
    ///
    /// # Errors
    ///
    /// Why it names none.
    pub fn new(name: &str) -> Result<Self, NoProgramName> {
        let name = NonEmptyString::new(name.to_lowercase()).ok_or(NoProgramName::Empty)?;
        let ending = name.as_str().rsplit_once('.').map(|(_, ending)| ending);
        if matches!(ending, Some("exe" | "bin")) {
            return Err(NoProgramName::HasEnding);
        }
        if name.as_str() == "any" {
            return Err(NoProgramName::IsAny);
        }
        Ok(Self(name))
    }

    /// The name.
    #[must_use]
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl TryFrom<String> for ProgramName {
    type Error = NoProgramName;

    fn try_from(name: String) -> Result<Self, Self::Error> {
        Self::new(&name)
    }
}

impl From<ProgramName> for NonEmptyString {
    fn from(name: ProgramName) -> Self {
        name.0
    }
}

impl fmt::Display for NoProgramName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Empty => "an empty program name",
            Self::HasEnding => "a program name with its file's ending",
            Self::IsAny => "`any` where one program is required",
        })
    }
}
