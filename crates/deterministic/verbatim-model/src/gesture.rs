//! Gesture identifiers.
//!
//! Verbatim follows NVDA's identifier scheme: `source:parts`, where the
//! source names the input kind (`kb` for keyboard; touch, braille, and
//! others join later) and the parts name keys or actions joined by plus
//! signs. Identifiers are normalized so binding lookups are order- and
//! case-insensitive: the whole identifier is lowercased and the parts are
//! sorted, exactly as NVDA normalizes them (`normalizeGestureIdentifier`, `inputCore.py` 976) — so `kb:Verbatim+V` and `kb:v+verbatim` are
//! the same gesture.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Serialize};

/// A normalized gesture identifier such as `kb:v+verbatim`.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(transparent)]
pub struct GestureId {
    normalized: String,
}

impl GestureId {
    /// Parses and normalizes an identifier like `kb:verbatim+v`.
    ///
    /// # Errors
    ///
    /// Returns an error when the identifier has no `source:` prefix, an
    /// empty source, or empty parts.
    pub fn parse(raw: &str) -> Result<Self, GestureParseError> {
        let (source, keys) = raw
            .split_once(':')
            .ok_or_else(|| GestureParseError::MissingSource(raw.to_string()))?;
        if source.is_empty() {
            return Err(GestureParseError::MissingSource(raw.to_string()));
        }
        let mut parts: Vec<String> = keys.split('+').map(str::to_lowercase).collect();
        if parts.iter().any(String::is_empty) {
            return Err(GestureParseError::EmptyPart(raw.to_string()));
        }
        parts.sort_unstable();
        Ok(Self {
            normalized: format!("{}:{}", source.to_lowercase(), parts.join("+")),
        })
    }

    /// The keyboard gesture of `parts`, in any order, normalized as
    /// [`parse`](Self::parse) normalizes the identifier it names.
    #[must_use]
    pub fn keyboard(parts: impl IntoIterator<Item = KeyPart>) -> Self {
        let mut parts: Vec<&str> = parts.into_iter().map(KeyPart::as_str).collect();
        parts.sort_unstable();
        Self {
            normalized: format!("kb:{}", parts.join("+")),
        }
    }

    /// The input source prefix, such as `kb`.
    #[must_use]
    pub fn source(&self) -> &str {
        self.normalized
            .split_once(':')
            .map_or("", |(source, _)| source)
    }

    /// The parts after the source, such as `v` and `verbatim`, in their
    /// normalized order.
    pub fn parts(&self) -> impl Iterator<Item = &str> {
        self.normalized
            .split_once(':')
            .into_iter()
            .flat_map(|(_, parts)| parts.split('+'))
    }

    /// The full normalized identifier.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.normalized
    }
}

/// One key's part of a keyboard gesture's identifier, such as `control`
/// or `v`: lower case, not empty, with no `+` or `:`, checked as each
/// constant is made, so that [`GestureId::keyboard`] cannot fail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KeyPart(&'static str);

impl KeyPart {
    /// The part named `name`.
    ///
    /// # Panics
    ///
    /// When `name` is empty or holds a capital, `+` or `:`, which in the
    /// constants that make every part fails the build.
    #[must_use]
    pub const fn new(name: &'static str) -> Self {
        let mut bytes = name.as_bytes();
        assert!(!bytes.is_empty(), "a key part is not empty");
        while let [byte, rest @ ..] = bytes {
            assert!(
                *byte != b'+' && *byte != b':' && !byte.is_ascii_uppercase(),
                "a key part is lower case, with no + or :"
            );
            bytes = rest;
        }
        Self(name)
    }

    /// The part's name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        self.0
    }
}

impl fmt::Display for GestureId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.normalized)
    }
}

impl FromStr for GestureId {
    type Err = GestureParseError;

    fn from_str(raw: &str) -> Result<Self, Self::Err> {
        Self::parse(raw)
    }
}

impl<'de> Deserialize<'de> for GestureId {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        Self::parse(&raw).map_err(serde::de::Error::custom)
    }
}

/// Error from [`GestureId::parse`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GestureParseError {
    /// The identifier has no `source:` prefix or an empty source.
    MissingSource(String),
    /// A plus-separated part is empty.
    EmptyPart(String),
}

impl fmt::Display for GestureParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MissingSource(raw) => {
                write!(f, "gesture identifier {raw:?} has no source prefix")
            }
            Self::EmptyPart(raw) => {
                write!(f, "gesture identifier {raw:?} has an empty key part")
            }
        }
    }
}

impl std::error::Error for GestureParseError {}

#[cfg(test)]
mod tests {
    use super::*;

    /// A chord made from its parts is the gesture its identifier names,
    /// whatever the parts' order or the identifier's case.
    #[test]
    fn a_chord_from_its_parts_is_the_gesture_its_identifier_names() {
        let [verbatim, shift, v] = ["verbatim", "shift", "v"].map(KeyPart::new);
        let parsed = GestureId::parse("kb:Shift+V+Verbatim").expect("parses");
        assert_eq!(GestureId::keyboard([verbatim, shift, v]), parsed);
        assert_eq!(GestureId::keyboard([v, verbatim, shift]), parsed);
        assert_eq!(
            GestureId::keyboard([v]),
            GestureId::parse("kb:v").expect("parses")
        );
        assert_ne!(GestureId::keyboard([v, shift]), parsed);
    }

    #[test]
    fn source_is_preserved() {
        let gesture = GestureId::parse("kb:tab").expect("parses");
        assert_eq!(gesture.source(), "kb");
    }

    #[test]
    fn parts_are_those_after_the_source_of_any_source() {
        let gesture = GestureId::parse("br(freedomScientific):Shift+dot1").expect("parses");
        assert_eq!(gesture.parts().collect::<Vec<_>>(), ["dot1", "shift"]);
    }

    #[test]
    fn missing_source_is_rejected() {
        for raw in ["verbatim+v", ":verbatim+v"] {
            assert_eq!(
                GestureId::parse(raw),
                Err(GestureParseError::MissingSource(raw.to_owned()))
            );
        }
    }

    #[test]
    fn empty_part_is_rejected() {
        assert_eq!(
            GestureId::parse("kb:verbatim+"),
            Err(GestureParseError::EmptyPart("kb:verbatim+".to_owned()))
        );
    }

    /// A gesture reads as its normalized identifier, is parsed from text as
    /// `parse` parses it, and a settings file's identifier that does not
    /// parse is refused saying why.
    #[test]
    fn a_gesture_reads_as_its_identifier_and_a_bad_one_says_why() {
        let gesture: GestureId = "kb:V+Verbatim".parse().expect("parses");
        assert_eq!(gesture.to_string(), "kb:v+verbatim");
        assert_eq!(
            GestureParseError::MissingSource("v".to_owned()).to_string(),
            "gesture identifier \"v\" has no source prefix"
        );
        let refused = serde_json::from_str::<GestureId>("\"kb:shift+\"").unwrap_err();
        assert_eq!(
            refused.to_string(),
            "gesture identifier \"kb:shift+\" has an empty key part"
        );
    }

    /// It is written as it is normalized; and one that does not parse, as in a
    /// settings file, is refused.
    #[test]
    fn serde_round_trips_through_normalization() {
        let gesture: GestureId = serde_json::from_str("\"KB:V+Verbatim\"").expect("deserializes");
        assert_eq!(gesture.as_str(), "kb:v+verbatim");
        assert_eq!(
            serde_json::to_string(&gesture).expect("serializes"),
            "\"kb:v+verbatim\""
        );
        for refused in ["\"kb:shift+\"", "\"kb:verbatim+\"", "\"v\""] {
            assert!(
                serde_json::from_str::<GestureId>(refused).is_err(),
                "{refused}"
            );
        }
    }
}
