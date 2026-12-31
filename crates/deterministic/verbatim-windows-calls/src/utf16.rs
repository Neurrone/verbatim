//! A string from outside Verbatim kept as the UTF-16 code units it was:
//! a `BSTR`, a `WinRT` string or a window's text, which may hold an
//! unpaired surrogate that no Rust string can.
//!
//! It is written as a JSON string in which each unpaired surrogate is the
//! `\uD800` to `\uDFFF` escape it is, which JSON's grammar allows
//! (RFC 8259, section 7). `serde_json` refuses such a string into a Rust
//! string, but reads it into bytes as generalized UTF-8, in which a lone
//! surrogate is the three bytes its code point would take; this module
//! reads those bytes back into code units with a decoder of its own.

use std::fmt;
use std::path::{Path, PathBuf};

use serde::de::{self, Deserializer, Visitor};
use serde::ser::{Error as _, Serializer};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

/// A string from outside, as its UTF-16 code units.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Utf16(Vec<u16>);

impl Utf16 {
    /// The string `units` are.
    #[must_use]
    pub fn new(units: Vec<u16>) -> Self {
        Self(units)
    }

    /// Its code units.
    #[must_use]
    pub fn units(&self) -> &[u16] {
        &self.0
    }

    /// The string as Rust text, each unpaired surrogate replaced by U+FFFD,
    /// for a report a person reads; never for a decision.
    #[must_use]
    pub fn lossy(&self) -> String {
        String::from_utf16_lossy(&self.0)
    }

    /// The path `path` names, exactly: on Windows its UTF-16 units as the
    /// system holds them, elsewhere its text, `None` for a path that is not
    /// text there.
    #[must_use]
    pub fn of_path(path: &Path) -> Option<Self> {
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStrExt as _;
            Some(Self(path.as_os_str().encode_wide().collect()))
        }
        #[cfg(not(windows))]
        {
            path.to_str().map(Self::from)
        }
    }

    /// The path these units name, [`of_path`](Self::of_path)'s inverse:
    /// `None` off Windows for units that are not text.
    #[must_use]
    pub fn path(&self) -> Option<PathBuf> {
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStringExt as _;
            Some(std::ffi::OsString::from_wide(&self.0).into())
        }
        #[cfg(not(windows))]
        {
            String::from_utf16(&self.0).ok().map(Into::into)
        }
    }

    /// The JSON string literal that holds these units, quotes included.
    #[must_use]
    pub fn json(&self) -> String {
        let mut text = String::with_capacity(self.0.len().saturating_add(2));
        text.push('"');
        for unit in char::decode_utf16(self.0.iter().copied()) {
            match unit {
                Ok('"') => text.push_str("\\\""),
                Ok('\\') => text.push_str("\\\\"),
                Ok('\n') => text.push_str("\\n"),
                Ok('\r') => text.push_str("\\r"),
                Ok('\t') => text.push_str("\\t"),
                Ok(c) if u32::from(c) < 0x20 => {
                    push_escape(&mut text, u32::from(c));
                }
                Ok(c) => text.push(c),
                Err(lone) => push_escape(&mut text, u32::from(lone.unpaired_surrogate())),
            }
        }
        text.push('"');
        text
    }
}

impl From<&str> for Utf16 {
    fn from(text: &str) -> Self {
        Self(text.encode_utf16().collect())
    }
}

/// The path of `name`, a plain name, in `folder`. A folder a Windows run recorded
/// keeps Windows' separator wherever its replay runs, so that the replay asks for
/// the path the run read; [`Path::join`] would put its own host's.
#[must_use]
pub fn under(folder: &Path, name: &str) -> PathBuf {
    let of_windows = |text: &&str| text.get(1..3) == Some(r":\") || text.starts_with(r"\\");
    match folder.to_str().filter(of_windows) {
        Some(text) => format!(r"{}\{name}", text.trim_end_matches('\\')).into(),
        None => folder.join(name),
    }
}

/// Appends `\uXXXX` for the code unit `unit`.
fn push_escape(text: &mut String, unit: u32) {
    use fmt::Write as _;
    // Writing to a `String` cannot fail.
    let _ = write!(text, "\\u{unit:04X}");
}

impl Serialize for Utf16 {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let raw = RawValue::from_string(self.json()).map_err(S::Error::custom)?;
        raw.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Utf16 {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        deserializer.deserialize_bytes(UnitsVisitor)
    }
}

/// Reads a JSON string, given as text or as generalized UTF-8 bytes.
struct UnitsVisitor;

impl Visitor<'_> for UnitsVisitor {
    type Value = Utf16;

    fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("a string of UTF-16 code units")
    }

    fn visit_str<E: de::Error>(self, text: &str) -> Result<Utf16, E> {
        Ok(Utf16::from(text))
    }

    fn visit_bytes<E: de::Error>(self, bytes: &[u8]) -> Result<Utf16, E> {
        wtf8_units(bytes).map(Utf16).ok_or_else(|| {
            E::custom("a string that is not generalized UTF-8, so not from UTF-16 code units")
        })
    }
}

/// The UTF-16 code units of generalized UTF-8 `bytes`, in which a
/// surrogate code point is encoded as any other three-byte one; none when
/// the bytes are malformed.
fn wtf8_units(bytes: &[u8]) -> Option<Vec<u16>> {
    let mut units = Vec::with_capacity(bytes.len());
    let mut rest = bytes;
    while let Some((&first, tail)) = rest.split_first() {
        let (point, used) = match first {
            0x00..=0x7F => (u32::from(first), 0),
            0xC2..=0xDF => (u32::from(first & 0x1F), 1),
            0xE0..=0xEF => (u32::from(first & 0x0F), 2),
            0xF0..=0xF4 => (u32::from(first & 0x07), 3),
            0x80..=0xC1 | 0xF5..=0xFF => return None,
        };
        let (continuation, after) = tail.split_at_checked(used)?;
        let mut point = point;
        for &byte in continuation {
            if byte & 0xC0 != 0x80 {
                return None;
            }
            point = (point << 6) | u32::from(byte & 0x3F);
        }
        let shortest = match used {
            0 => 0,
            1 => 0x80,
            2 => 0x800,
            _ => 0x1_0000,
        };
        if point < shortest || point > 0x10_FFFF {
            return None;
        }
        if let Ok(unit) = u16::try_from(point) {
            units.push(unit);
        } else {
            let above = point.checked_sub(0x1_0000)?;
            units.push(u16::try_from(0xD800 | (above >> 10)).ok()?);
            units.push(u16::try_from(0xDC00 | (above & 0x3FF)).ok()?);
        }
        rest = after;
    }
    Some(units)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn round_trip(units: &[u16]) -> Utf16 {
        let text = serde_json::to_string(&Utf16::new(units.to_vec())).unwrap();
        serde_json::from_str(&text).unwrap()
    }

    #[test]
    fn an_unpaired_surrogate_is_written_as_its_escape_and_read_back() {
        let units = [0x0061, 0xD800, 0x0062, 0xDFFF];
        let written = serde_json::to_string(&Utf16::new(units.to_vec())).unwrap();
        assert_eq!(written, "\"a\\uD800b\\uDFFF\"");
        assert_eq!(round_trip(&units).units(), units);
    }

    #[cfg(windows)]
    #[test]
    fn a_path_that_is_not_text_survives_as_its_units() {
        use std::os::windows::ffi::OsStringExt as _;
        let units = [0x0043, 0x003A, 0x005C, 0xD800, 0x0061];
        let path = std::path::PathBuf::from(std::ffi::OsString::from_wide(&units));
        let held = Utf16::of_path(&path).unwrap();
        assert_eq!(held.units(), units);
        assert_eq!(held.path().unwrap(), path);
    }

    /// A recorded Windows folder keeps Windows' separator on whichever host the
    /// test runs, and the host's own folders are joined as it joins them.
    #[test]
    fn a_name_is_joined_as_its_folder_is_written() {
        for (folder, path) in [
            (r"F:\a b\stage", r"F:\a b\stage\sounds"),
            (r"F:\", r"F:\sounds"),
            (r"\\server\share", r"\\server\share\sounds"),
        ] {
            assert_eq!(under(Path::new(folder), "sounds").to_str(), Some(path));
        }
        for own in [Path::new("/tmp/stage"), Path::new("stage")] {
            assert_eq!(under(own, "sounds"), own.join("sounds"));
        }
    }

    #[test]
    fn a_paired_surrogate_and_escapes_survive() {
        let units: Vec<u16> = "q\"\\\n\u{1}é😀".encode_utf16().collect();
        assert_eq!(round_trip(&units).units(), units);
    }

    #[test]
    fn a_string_with_no_escape_is_read_as_its_units() {
        let read: Utf16 = serde_json::from_str("\"plain\"").unwrap();
        assert_eq!(read, Utf16::from("plain"));
    }

    #[test]
    fn malformed_bytes_are_refused() {
        let refused: [(&str, &[u8]); 8] = [
            ("two bytes for one's", &[0xC0, 0x80]),
            ("no continuation", &[0xE0, 0x41, 0x41]),
            ("three bytes for two's", &[0xE0, 0x9F, 0xBF]),
            ("four bytes for three's", &[0xF0, 0x8F, 0xBF, 0xBF]),
            ("above U+10FFFF", &[0xF4, 0x90, 0x80, 0x80]),
            ("cut short after one", &[0xC3]),
            ("cut short after two", &[0x61, 0xE2, 0x82]),
            ("cut short after three", &[0xF0, 0x9F, 0x98]),
        ];
        for (why, bytes) in refused {
            assert_eq!(wtf8_units(bytes), None, "{why}");
        }
        // A lone surrogate, and the least and greatest of three bytes and of four.
        let taken: [(&[u8], &[u16]); 5] = [
            (&[0xE0, 0xA0, 0x80], &[0x800]),
            (&[0xED, 0xA0, 0x80], &[0xD800]),
            (&[0xEF, 0xBF, 0xBF], &[0xFFFF]),
            (&[0xF0, 0x90, 0x80, 0x80], &[0xD800, 0xDC00]),
            (&[0xF4, 0x8F, 0xBF, 0xBF], &[0xDBFF, 0xDFFF]),
        ];
        for (bytes, units) in taken {
            assert_eq!(wtf8_units(bytes).as_deref(), Some(units), "{bytes:X?}");
        }
    }

    /// A string held as a value is read as its units; JSON whose string's
    /// bytes are not generalized UTF-8, or a value that is no string, is
    /// refused saying why.
    #[test]
    fn a_string_value_is_read_and_anything_else_refused() {
        let value = serde_json::Value::String("plain".to_owned());
        assert_eq!(
            serde_json::from_value::<Utf16>(value).unwrap(),
            Utf16::from("plain")
        );
        let malformed = serde_json::from_slice::<Utf16>(b"\"\xC0\x80\"").unwrap_err();
        assert_eq!(
            malformed.to_string(),
            "a string that is not generalized UTF-8, so not from UTF-16 code units at line 1 column 4"
        );
        let number = serde_json::from_str::<Utf16>("7").unwrap_err();
        assert_eq!(
            number.to_string(),
            "invalid type: integer `7`, expected a string of UTF-16 code units at line 1 column 1"
        );
    }
}
