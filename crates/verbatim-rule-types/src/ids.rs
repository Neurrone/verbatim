//! What a module and a rule are known by.

use serde::{Deserialize, Serialize};
use verbatim_model::class::NonEmptyString;

/// A module's name, which is its folder's: one folder inside the folder of
/// modules, never a path out of it, a stream or a device.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ModuleName(String);

/// The names Windows keeps for devices in every folder, whatever ending
/// follows them. The numbered ones take the superscript digits too.
/// <https://learn.microsoft.com/windows/win32/fileio/naming-a-file>
const DEVICES: &[&str] = &["con", "prn", "aux", "nul", "conin$", "conout$"];
const NUMBERED_DEVICES: &[&str] = &["com", "lpt"];

/// Whether Windows takes a file of this name for a device.
fn is_device(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default();
    let stem = stem.trim_end_matches(' ').to_lowercase();
    let is_numbered = |device: &&str| {
        let number = stem.strip_prefix(device).unwrap_or_default();
        let mut digits = number.chars();
        let is_digit = |digit| matches!(digit, '0'..='9' | '\u{b9}' | '\u{b2}' | '\u{b3}');
        digits.next().is_some_and(is_digit) && digits.next().is_none()
    };
    DEVICES.contains(&stem.as_str()) || NUMBERED_DEVICES.iter().any(is_numbered)
}

impl ModuleName {
    /// The module whose folder has this name, or `None` for a text that could
    /// name anything outside the folder of modules, a stream or a device.
    /// Windows may still open a folder by another case or by its short name, so
    /// a name from a request is looked up among the folders there are.
    #[must_use]
    pub fn new(name: &str) -> Option<Self> {
        let is_kept = |each: char| {
            each.is_control()
                || matches!(each, '/' | '\\' | ':' | '<' | '>' | '"' | '|' | '?' | '*')
        };
        let is_folder = !name.is_empty()
            && !name.contains(is_kept)
            && !name.contains("..")
            // Windows drops these, and opens another folder.
            && !name.ends_with(['.', ' '])
            && !is_device(name);
        is_folder.then(|| Self(name.to_owned()))
    }

    /// The name.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether the two name one folder, as Windows compares names: without
    /// case. A folder made to be told apart by case can hold two such.
    #[must_use]
    pub fn is_same_folder(&self, other: &Self) -> bool {
        self.0.to_lowercase() == other.0.to_lowercase()
    }
}

impl TryFrom<String> for ModuleName {
    type Error = String;

    fn try_from(name: String) -> Result<Self, String> {
        Self::new(&name).ok_or_else(|| format!("{name:?} cannot be a module's folder"))
    }
}

impl From<ModuleName> for String {
    fn from(name: ModuleName) -> Self {
        name.0
    }
}

/// A rule's name, once in its file, whatever the kinds of the others.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct RuleId(NonEmptyString);

impl RuleId {
    /// The rule named so, or `None` for an empty text.
    #[must_use]
    pub fn new(id: String) -> Option<Self> {
        NonEmptyString::new(id).map(Self)
    }

    /// The name.
    #[must_use]
    pub fn as_str(&self) -> &str {
        self.0.as_str()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_module_s_name_never_leaves_its_folder() {
        for good in [
            "explorer",
            "Visual Studio",
            "a.b",
            ".hidden",
            "conference",
            "com",
            "com10",
            "lpt",
            "콘솔",
        ] {
            let name = ModuleName::new(good).unwrap();
            assert_eq!(name.as_str(), good);
            let written = serde_json::to_string(&name).unwrap();
            assert_eq!(written, format!("\"{good}\""));
            assert_eq!(serde_json::from_str::<ModuleName>(&written).unwrap(), name);
        }
        for bad in [
            "",
            ".",
            "..",
            "a..b",
            "a/b",
            "a\\b",
            "\\\\host",
            "c:",
            "a:stream",
            "a\0",
            "a\n",
            "a\u{85}",
            "a.",
            "a ",
            " ",
            "CON",
            "nul.txt",
            "Aux .toml",
            "com1",
            "COM0",
            "lpt9.a",
            "com\u{b9}",
            "conin$",
            "a?",
            "*",
            "a|b",
            "<a>",
            "\"a\"",
        ] {
            assert_eq!(ModuleName::new(bad), None, "{bad:?}");
            let written = serde_json::to_string(bad).unwrap();
            assert!(
                serde_json::from_str::<ModuleName>(&written).is_err(),
                "{bad:?}"
            );
        }
    }
}
