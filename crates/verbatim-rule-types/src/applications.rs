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

impl Applications {
    /// Whether the program `name` is one of them: one with no name is only of
    /// [`Any`](Self::Any).
    #[must_use]
    pub fn include(&self, name: Option<&ProgramName>) -> bool {
        match self {
            Self::Any => true,
            Self::Programs { names, .. } => {
                name.is_some_and(|name| names.iter().any(|each| each == name))
            }
        }
    }
}

/// A program's name without its file's ending, in lower case, since letters'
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

#[cfg(test)]
mod tests {
    use super::*;

    /// A program with no name is only of the modules for every program.
    #[test]
    fn a_module_is_for_the_programs_it_names() {
        let name = |name| ProgramName::new(name).expect("a program's name");
        let programs = Applications::Programs {
            names: OneOrMore::new([name("word"), name("excel")]).expect("two names"),
            sleep_mode: false,
        };
        let included = |of: &Applications| {
            [Some(name("excel")), Some(name("exce")), None].map(|name| of.include(name.as_ref()))
        };
        assert_eq!(included(&programs), [true, false, false]);
        assert_eq!(included(&Applications::Any), [true; 3]);
    }
}
