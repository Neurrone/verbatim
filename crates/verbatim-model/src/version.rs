//! The version of a program, as a rule's `application-version` compares it.

use std::fmt;

use serde::{Deserialize, Serialize};

/// A program's version: the numbers its text starts with, ordered part by part,
/// an absent part counting as 0. A text need not hold four numbers, nor only
/// numbers: `2.1`, `8, 0, 1` and `16.0.4266.1001 (rel)` are all versions
/// programs write. On the wire it is its numbers with dots between them.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ProgramVersion(Vec<u64>);

impl ProgramVersion {
    /// The version a rule writes, or none for a text that is not wholly
    /// numbers with a dot between each two, or whose number is too large to
    /// hold: a rule's author is told of either, where a program's text is taken
    /// as far as it goes ([`Self::at_start_of`]).
    #[must_use]
    pub fn written(text: &str) -> Option<Self> {
        let is_number = |part: &str| {
            part.bytes().all(|byte| byte.is_ascii_digit()) && part.parse::<u64>().is_ok()
        };
        let is_whole = text.split('.').all(is_number);
        is_whole.then(|| Self::at_start_of(text)).flatten()
    }

    /// The version `text` starts with, numbers with a dot between each two, or
    /// none for a text that starts with no digit. A number too large to hold
    /// counts as the largest there is.
    #[must_use]
    pub fn at_start_of(text: &str) -> Option<Self> {
        let mut parts = Vec::new();
        for part in text.split('.') {
            let other = |byte: u8| !byte.is_ascii_digit();
            let end = part.bytes().position(other);
            let digits = part.get(..end.unwrap_or(part.len())).unwrap_or_default();
            if !digits.is_empty() {
                // Only digits, so what fails to parse is too large.
                parts.push(digits.parse().unwrap_or(u64::MAX));
            }
            if digits.is_empty() || end.is_some() {
                break;
            }
        }
        if parts.is_empty() {
            return None;
        }
        // Without the zeros it ends with, "16.0" is "16", so that the order of
        // the lists is the versions' own.
        while parts.last() == Some(&0) {
            parts.pop();
        }
        Some(Self(parts))
    }
}

impl fmt::Display for ProgramVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut parts = self.0.iter();
        write!(f, "{}", parts.next().unwrap_or(&0))?;
        parts.try_for_each(|part| write!(f, ".{part}"))
    }
}

impl TryFrom<String> for ProgramVersion {
    type Error = &'static str;

    fn try_from(text: String) -> Result<Self, Self::Error> {
        Self::written(&text).ok_or("no version of numbers and dots")
    }
}

impl From<ProgramVersion> for String {
    fn from(version: ProgramVersion) -> Self {
        version.to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::ProgramVersion;

    #[test]
    fn a_version_is_the_numbers_its_text_starts_with() {
        let version = ProgramVersion::at_start_of;
        for (text, same) in [
            ("16.0.4266.1001 (rel)", "16.0.4266.1001"),
            ("8, 0, 1", "8"),
            ("1.2-beta.3", "1.2"),
            ("1.2.x", "1.2"),
            ("1..2", "1"),
            ("16.", "16"),
            ("16.0", "16"),
        ] {
            assert!(version(text).is_some(), "{text}");
            assert_eq!(version(text), version(same), "{text}");
        }
        for none in ["", ".1", "v1.2", " 1", "-1", "\u{661}"] {
            assert_eq!(version(none), None, "{none}");
        }
    }

    #[test]
    fn a_rule_writes_nothing_but_numbers_and_dots() {
        for (text, wire) in [("16.0.15000", "16.0.15000"), ("16.0", "16"), ("0.0", "0")] {
            let version = ProgramVersion::written(text).unwrap();
            assert_eq!(Some(&version), ProgramVersion::at_start_of(text).as_ref());
            let sent = serde_json::to_string(&version).unwrap();
            assert_eq!(sent, format!("\"{wire}\""));
            assert_eq!(
                serde_json::from_str::<ProgramVersion>(&sent).unwrap(),
                version
            );
        }
        for wrong in [
            "",
            ".",
            "1.",
            ".1",
            "1..2",
            "1.x",
            "16 (rel)",
            "+1",
            "-1",
            " 1",
            "1.99999999999999999999",
        ] {
            assert_eq!(ProgramVersion::written(wrong), None, "{wrong}");
            let sent = serde_json::to_string(wrong).unwrap();
            assert!(
                serde_json::from_str::<ProgramVersion>(&sent).is_err(),
                "{wrong}"
            );
        }
    }

    #[test]
    fn versions_are_ordered_part_by_part_as_numbers() {
        let version = |text| ProgramVersion::at_start_of(text).unwrap();
        assert!(version("16.0.9999") < version("16.0.15000"));
        assert!(version("9.1") < version("10"));
        assert!(version("16") < version("16.0.0.0.1"));
        assert!(version("0") < version("0.1"));
        assert!(version("1.5") < version("1.99999999999999999999"));
    }
}
