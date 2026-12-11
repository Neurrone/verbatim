//! The raw values a recording holds: what Windows or an application gave
//! back, before any of Verbatim's code decided what it means
//! (`docs/design/recording.md`, sections 3.1 and 6.2). Each keeps the type
//! it came as, so the parse a replay runs sees what the live run's parse
//! saw.

use serde::de::{self, Deserializer};
use serde::{Deserialize, Serialize, Serializer};

use crate::ObjectId;
use crate::utf16::Utf16;

/// One raw value. A call's arguments and its answer are made of these.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Raw {
    /// A signed integer: a Win32 return, an `int`, a handle's value.
    Int(i64),
    /// An unsigned integer.
    Uint(u64),
    /// A floating-point number, written as its IEEE 754 bits, so that a
    /// NaN, an infinity and a negative zero, which JSON's numbers cannot
    /// hold, come back exactly.
    Float(F64Bits),
    /// A Boolean.
    Bool(bool),
    /// A string from outside, as its UTF-16 code units.
    Str(Utf16),
    /// Bytes, written as lowercase hexadecimal.
    Bytes(Bytes),
    /// An object, by its recording id.
    Object(ObjectId),
    /// An `HRESULT`, as the number it is.
    Hresult(i32),
    /// A `VARIANT`.
    Variant(Box<RawAnswer>),
    /// A remote program's operand.
    Operand(Box<Operand>),
    /// A null: a null pointer or an empty `WinRT` value.
    Null,
    /// UI Automation's reserved not-supported value, the object
    /// `UiaGetReservedNotSupportedValue` gives, which a property's answer
    /// holds where the element does not support the property: apart from
    /// `VT_EMPTY` and from any other object.
    NotSupported,
    /// UI Automation's reserved mixed-attribute value, the object
    /// `UiaGetReservedMixedAttributeValue` gives, which a text attribute's
    /// answer holds where the attribute varies over the range.
    Mixed,
    /// An object of an interface the writer reads none of: a returned
    /// object that is neither a value, a vector, an element nor a range.
    Unrecognized,
    /// Several values: a call's outputs, an array's items.
    List(Vec<Raw>),
}

impl Raw {
    /// A handle's value, such as a window's, which is pointer-sized.
    #[must_use]
    #[expect(
        clippy::as_conversions,
        reason = "a pointer-sized value is at most 64 bits on every target Verbatim builds for, so the widening is exact"
    )]
    pub fn handle(value: isize) -> Self {
        Self::Int(value as i64)
    }

    /// An unsigned pointer-sized value, such as a message's `WPARAM`.
    #[must_use]
    #[expect(
        clippy::as_conversions,
        reason = "a pointer-sized value is at most 64 bits on every target Verbatim builds for, so the widening is exact"
    )]
    pub fn size(value: usize) -> Self {
        Self::Uint(value as u64)
    }
}

/// A `VARIANT` as Windows gave it, `{ "vt": n, "v": ... }`: its type tag
/// and its payload, every type kept, `VT_EMPTY` and UI Automation's
/// not-supported value apart (`docs/design/recording.md`, section 3.1).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RawAnswer {
    /// The `VARTYPE`, flags included.
    pub vt: u16,
    /// The payload as stored.
    pub v: Raw,
}

/// One operand a remote program produced, `{ "type": n, "v": ... }`: its
/// `WinRT` `PropertyType` and payload as stored, read only by the getter for
/// its own stored type (`docs/design/recording.md`, section 3.1).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Operand {
    /// The `PropertyType`.
    #[serde(rename = "type")]
    pub property_type: i32,
    /// The payload as stored.
    pub v: Raw,
}

/// A floating-point number as its bits.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct F64Bits(pub u64);

impl F64Bits {
    /// The bits of `value`.
    #[must_use]
    pub fn of(value: f64) -> Self {
        Self(value.to_bits())
    }

    /// The number.
    #[must_use]
    pub fn value(self) -> f64 {
        f64::from_bits(self.0)
    }
}

/// Bytes, written as lowercase hexadecimal, two digits a byte.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Bytes(pub Vec<u8>);

impl Serialize for Bytes {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        const DIGITS: &[u8; 16] = b"0123456789abcdef";
        let text: String = self
            .0
            .iter()
            .flat_map(|byte| [byte >> 4, byte & 0xF])
            .filter_map(|digit| DIGITS.get(usize::from(digit)).copied().map(char::from))
            .collect();
        serializer.serialize_str(&text)
    }
}

impl<'de> Deserialize<'de> for Bytes {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let text = String::deserialize(deserializer)?;
        let bad = || de::Error::custom(format!("{text:?} is not bytes in lowercase hexadecimal"));
        if text.len() % 2 != 0
            || !text
                .bytes()
                .all(|digit| digit.is_ascii_digit() || (b'a'..=b'f').contains(&digit))
        {
            return Err(bad());
        }
        text.as_bytes()
            .chunks(2)
            .map(|pair| {
                std::str::from_utf8(pair)
                    .ok()
                    .and_then(|pair| u8::from_str_radix(pair, 16).ok())
                    .ok_or_else(bad)
            })
            .collect::<Result<Vec<u8>, D::Error>>()
            .map(Self)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_variant_is_written_as_its_type_and_payload() {
        let value = Raw::Variant(Box::new(RawAnswer {
            vt: 8,
            v: Raw::Str(Utf16::new(vec![0x41, 0xDC00])),
        }));
        let text = serde_json::to_string(&value).unwrap();
        assert_eq!(text, r#"{"variant":{"vt":8,"v":{"str":"A\uDC00"}}}"#);
        assert_eq!(serde_json::from_str::<Raw>(&text).unwrap(), value);
    }

    #[test]
    fn an_operand_is_written_as_its_type_and_payload() {
        let value = Raw::Operand(Box::new(Operand {
            property_type: 7,
            v: Raw::List(vec![Raw::Object("o2.5".parse().unwrap()), Raw::Null]),
        }));
        let text = serde_json::to_string(&value).unwrap();
        assert_eq!(
            text,
            r#"{"operand":{"type":7,"v":{"list":[{"object":"o2.5"},"null"]}}}"#
        );
        assert_eq!(serde_json::from_str::<Raw>(&text).unwrap(), value);
    }

    #[test]
    fn the_not_supported_value_is_apart_from_an_empty_variant() {
        let not_supported = Raw::Variant(Box::new(RawAnswer {
            vt: 13,
            v: Raw::NotSupported,
        }));
        let empty = Raw::Variant(Box::new(RawAnswer {
            vt: 0,
            v: Raw::Null,
        }));
        let text = serde_json::to_string(&not_supported).unwrap();
        assert_eq!(text, r#"{"variant":{"vt":13,"v":"not_supported"}}"#);
        assert_eq!(serde_json::from_str::<Raw>(&text).unwrap(), not_supported);
        assert_ne!(
            serde_json::to_string(&empty).unwrap(),
            text,
            "VT_EMPTY is written apart"
        );
    }

    #[test]
    fn bytes_are_hexadecimal() {
        let value = Raw::Bytes(Bytes(vec![0, 1, 2, 255]));
        let text = serde_json::to_string(&value).unwrap();
        assert_eq!(text, r#"{"bytes":"000102ff"}"#);
        assert_eq!(serde_json::from_str::<Raw>(&text).unwrap(), value);
        for bad in ["!", "0", "0G", "FF", "+1"] {
            let text = format!(r#"{{"bytes":"{bad}"}}"#);
            assert!(serde_json::from_str::<Raw>(&text).is_err(), "{bad}");
        }
    }
}
