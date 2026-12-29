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

/// An empty text, which is no program's name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EmptyName;

impl ProgramName {
    /// The program `name` names, whatever its case. Every text but an empty one
    /// is a name a program can have, `any` and one with another ending
    /// included: [`Applications::Any`] is what stands for every program.
    #[must_use]
    pub fn new(name: &str) -> Option<Self> {
        NonEmptyString::new(name.to_lowercase()).map(Self)
    }

    /// The name.
    #[must_use]
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

impl TryFrom<String> for ProgramName {
    type Error = EmptyName;

    fn try_from(name: String) -> Result<Self, Self::Error> {
        Self::new(&name).ok_or(EmptyName)
    }
}

impl From<ProgramName> for NonEmptyString {
    fn from(name: ProgramName) -> Self {
        name.0
    }
}

impl fmt::Display for EmptyName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("an empty program name")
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

    /// A program may be named as an author may not write it: `tool.bin.exe` runs
    /// as `tool.bin`, and `any.exe` as `any`, which is one program.
    #[test]
    fn a_program_has_any_name_but_an_empty_one() {
        for name in ["tool.bin", "setup.exe", "any"] {
            assert_eq!(ProgramName::new(name).expect("a name").as_str(), name);
        }
        assert_eq!(ProgramName::new(""), None);
    }
}
