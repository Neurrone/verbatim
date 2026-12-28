//! The version of a program, as a rule's `application-version` compares it.

/// A program's version: the numbers its text starts with, ordered part by part,
/// an absent part counting as 0. A text need not hold four numbers, nor only
/// numbers: `2.1`, `8, 0, 1` and `16.0.4266.1001 (rel)` are all versions
/// programs write.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct ProgramVersion(Vec<u64>);

impl ProgramVersion {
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
    fn versions_are_ordered_part_by_part_as_numbers() {
        let version = |text| ProgramVersion::at_start_of(text).unwrap();
        assert!(version("16.0.9999") < version("16.0.15000"));
        assert!(version("9.1") < version("10"));
        assert!(version("16") < version("16.0.0.0.1"));
        assert!(version("0") < version("0.1"));
        assert!(version("1.5") < version("1.99999999999999999999"));
    }
}
