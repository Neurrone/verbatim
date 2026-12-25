//! What an operation answered: its results, each read as its type.
//!
//! Follows NVDA's `source/UIAHandler/_remoteOps/operation.py` and
//! `nvdaHelper/UIARemote/lowLevel.cpp` (copyright NV Access Limited and
//! contributors, GPL version 2 or later, used here under GPL-3.0-or-later).

use verbatim_uia::Answered;
use windows::Foundation::{IPropertyValue, PropertyType};
use windows::UI::UIAutomation::Core::AutomationRemoteOperationResult;
use windows::Win32::UI::Accessibility::{IUIAutomationElement, IUIAutomationTextRange};
use windows::core::{IInspectable, Interface};
use windows_collections::IVector;

use super::operand_id;
use crate::builder::{Reg, kind};
use crate::error::Error;

/// The results of one run.
pub struct Outcome {
    pub(super) result: AutomationRemoteOperationResult,
}

impl std::fmt::Debug for Outcome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Outcome")
    }
}

/// An element or a range a run gave back, to be given its recording id.
pub enum Received {
    /// An element.
    Element(Answered),
    /// A text range.
    TextRange(IUIAutomationTextRange),
}

impl Outcome {
    /// Whether the run produced a value for `reg` (it was requested, and
    /// the run reached the instruction that set it).
    ///
    /// # Errors
    ///
    /// The query's own failure.
    pub fn has<K>(&self, reg: Reg<K>) -> windows::core::Result<bool> {
        self.result.HasOperand(operand_id(reg.id()))
    }

    /// `Ok` when the run produced a value for `reg`.
    fn produced<K>(&self, reg: Reg<K>) -> Result<(), Error> {
        match self.has(reg) {
            Ok(true) => Ok(()),
            Ok(false) => Err(Error::MissingResult(reg.id())),
            Err(error) => Err(Error::Uia(error)),
        }
    }

    /// `reg`'s value, converted to its Rust type.
    ///
    /// # Errors
    ///
    /// [`Error::MissingResult`] when the run produced no value for it,
    /// [`Error::Uia`] when that cannot be asked, and [`Error::ResultType`]
    /// when the value is not of `K`'s type.
    pub fn get<K: Read>(&self, reg: Reg<K>) -> Result<K::Value, Error> {
        let operand = reg.id();
        self.produced(reg)?;
        let raw = match self.result.GetOperand(operand_id(operand)) {
            Ok(raw) => Some(raw),
            // A null value comes back as a null pointer, which `windows`
            // reports as an error carrying no failure code.
            Err(error) if error.code().is_ok() => None,
            Err(error) => return Err(Error::ResultType { operand, error }),
        };
        K::read(raw).map_err(|error| Error::ResultType { operand, error })
    }

    /// A string register's value as the provider gave it, UTF-16, never
    /// decoded, or null.
    ///
    /// # Errors
    ///
    /// [`Error::MissingResult`] when the run produced no value for it,
    /// [`Error::Uia`] when that cannot be asked, and [`Error::ResultType`]
    /// when the value is neither null nor a string.
    pub fn get_utf16(&self, reg: Reg<kind::Str>) -> Result<StrRead, Error> {
        let operand = reg.id();
        self.produced(reg)?;
        let raw = match self.result.GetOperand(operand_id(operand)) {
            Ok(raw) => Some(raw),
            // A null value comes back as a null pointer, which `windows`
            // reports as an error carrying no failure code.
            Err(error) if error.code().is_ok() => None,
            Err(error) => return Err(Error::ResultType { operand, error }),
        };
        StrRead::of(raw).map_err(|error| Error::ResultType { operand, error })
    }
}

/// A string register's value, UTF-16 as the provider gave it, or null,
/// which a provider may give for an empty string: the caller says what a
/// null means where it reads one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StrRead {
    /// The value was null.
    Null,
    /// The string.
    Text(Vec<u16>),
}

impl StrRead {
    /// The value `raw` (`None` for null) read as a string.
    ///
    /// # Errors
    ///
    /// `E_NOINTERFACE` when it is neither null nor a string, or the COM
    /// error its read gave.
    fn of(raw: Option<IInspectable>) -> windows::core::Result<Self> {
        let Some(raw) = raw else {
            return Ok(Self::Null);
        };
        let value = raw.cast::<IPropertyValue>()?;
        if value.Type()? != PropertyType::String {
            return Err(windows::core::Error::from(
                windows::Win32::Foundation::E_NOINTERFACE,
            ));
        }
        Ok(Self::Text(value.GetString()?.to_vec()))
    }
}

/// A result's value when its type is known only at run time.
#[derive(Clone, Debug)]
pub enum Value {
    /// Null.
    Null,
    /// A boolean.
    Bool(bool),
    /// A signed integer.
    Int(i32),
    /// An unsigned integer.
    Uint(u32),
    /// A 64-bit integer.
    Int64(i64),
    /// A double, or a single widened to one.
    Double(f64),
    /// A UTF-16 code unit.
    Char(u16),
    /// A string as the provider gave it, UTF-16, never decoded: a character
    /// may be split between two of an array's.
    String(Vec<u16>),
    /// A point.
    Point {
        /// The horizontal coordinate.
        x: f32,
        /// The vertical coordinate.
        y: f32,
    },
    /// A rectangle.
    Rect {
        /// The left edge.
        x: f32,
        /// The top edge.
        y: f32,
        /// The width.
        width: f32,
        /// The height.
        height: f32,
    },
    /// An integer array, such as a runtime id.
    IntArray(Vec<i32>),
    /// An element, with any cache the program populated.
    Element(Answered),
    /// A text range.
    TextRange(IUIAutomationTextRange),
    /// An array.
    Array(Vec<Value>),
    /// Something else, left as the object Windows returned.
    Other(IInspectable),
}

impl Value {
    /// Converts one returned object.
    ///
    /// # Errors
    ///
    /// The COM error from reading a property value or an array.
    pub fn from_inspectable(raw: Option<IInspectable>) -> windows::core::Result<Self> {
        let Some(raw) = raw else {
            return Ok(Self::Null);
        };
        if let Ok(value) = raw.cast::<IPropertyValue>() {
            return Ok(match value.Type()? {
                PropertyType::Empty => Self::Null,
                PropertyType::Boolean => Self::Bool(value.GetBoolean()?),
                PropertyType::Int32 => Self::Int(value.GetInt32()?),
                PropertyType::UInt32 => Self::Uint(value.GetUInt32()?),
                PropertyType::Int64 => Self::Int64(value.GetInt64()?),
                PropertyType::Double => Self::Double(value.GetDouble()?),
                PropertyType::Single => Self::Double(f64::from(value.GetSingle()?)),
                PropertyType::Char16 => Self::Char(value.GetChar16()?),
                PropertyType::String => Self::String(value.GetString()?.to_vec()),
                PropertyType::Point => {
                    let point = value.GetPoint()?;
                    Self::Point {
                        x: point.X,
                        y: point.Y,
                    }
                }
                PropertyType::Rect => {
                    let rect = value.GetRect()?;
                    Self::Rect {
                        x: rect.X,
                        y: rect.Y,
                        width: rect.Width,
                        height: rect.Height,
                    }
                }
                PropertyType::Int32Array => {
                    let mut array = windows::core::Array::<i32>::new();
                    value.GetInt32Array(&mut array)?;
                    Self::IntArray(array.to_vec())
                }
                _ => Self::Other(raw),
            });
        }
        if let Ok(vector) = raw.cast::<IVector<IInspectable>>() {
            let size = vector.Size()?;
            let mut items = Vec::with_capacity(usize::try_from(size).unwrap_or(0));
            for index in 0..size {
                let item = match vector.GetAt(index) {
                    Ok(item) => Some(item),
                    Err(error) if error.code().is_ok() => None,
                    Err(error) => return Err(error),
                };
                items.push(Self::from_inspectable(item)?);
            }
            return Ok(Self::Array(items));
        }
        if let Ok(element) = raw.cast::<IUIAutomationElement>() {
            return Ok(Self::Element(Answered::new(element)));
        }
        if let Ok(range) = raw.cast::<IUIAutomationTextRange>() {
            return Ok(Self::TextRange(range));
        }
        Ok(Self::Other(raw))
    }
}

/// How a register's kind is read back into Rust.
pub trait Read {
    /// The Rust type the value becomes.
    type Value;

    /// Converts the returned object (`None` for null).
    ///
    /// # Errors
    ///
    /// The COM error when the object is not of this kind.
    fn read(raw: Option<IInspectable>) -> windows::core::Result<Self::Value>;
}

fn property_value(raw: Option<IInspectable>) -> windows::core::Result<IPropertyValue> {
    raw.ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_POINTER))?
        .cast()
}

impl Read for kind::Int {
    type Value = i32;
    fn read(raw: Option<IInspectable>) -> windows::core::Result<i32> {
        property_value(raw)?.GetInt32()
    }
}

impl Read for kind::Uint {
    type Value = u32;
    fn read(raw: Option<IInspectable>) -> windows::core::Result<u32> {
        property_value(raw)?.GetUInt32()
    }
}

impl Read for kind::Bool {
    type Value = bool;
    fn read(raw: Option<IInspectable>) -> windows::core::Result<bool> {
        property_value(raw)?.GetBoolean()
    }
}

impl Read for kind::Double {
    type Value = f64;
    fn read(raw: Option<IInspectable>) -> windows::core::Result<f64> {
        property_value(raw)?.GetDouble()
    }
}

impl Read for kind::Char {
    type Value = u16;
    fn read(raw: Option<IInspectable>) -> windows::core::Result<u16> {
        property_value(raw)?.GetChar16()
    }
}

impl Read for kind::Str {
    type Value = String;
    fn read(raw: Option<IInspectable>) -> windows::core::Result<String> {
        Ok(property_value(raw)?.GetString()?.to_string())
    }
}

impl Read for kind::Element {
    type Value = Option<IUIAutomationElement>;
    fn read(raw: Option<IInspectable>) -> windows::core::Result<Self::Value> {
        raw.map(|raw| raw.cast()).transpose()
    }
}

impl Read for kind::TextRange {
    type Value = Option<IUIAutomationTextRange>;
    fn read(raw: Option<IInspectable>) -> windows::core::Result<Self::Value> {
        raw.map(|raw| raw.cast()).transpose()
    }
}

impl Read for kind::Array {
    type Value = Vec<Value>;
    fn read(raw: Option<IInspectable>) -> windows::core::Result<Vec<Value>> {
        match Value::from_inspectable(raw)? {
            Value::Array(items) => Ok(items),
            Value::Null
            | Value::Bool(_)
            | Value::Int(_)
            | Value::Uint(_)
            | Value::Int64(_)
            | Value::Double(_)
            | Value::Char(_)
            | Value::String(_)
            | Value::Point { .. }
            | Value::Rect { .. }
            | Value::IntArray(_)
            | Value::Element(_)
            | Value::TextRange(_)
            | Value::Other(_) => Err(windows::core::Error::from(
                windows::Win32::Foundation::E_NOINTERFACE,
            )),
        }
    }
}

impl Read for kind::Any {
    type Value = Value;
    fn read(raw: Option<IInspectable>) -> windows::core::Result<Value> {
        Value::from_inspectable(raw)
    }
}

#[cfg(test)]
mod tests {
    use windows::Foundation::PropertyValue;
    use windows::core::HSTRING;

    use super::*;

    /// A null string register reads as null, not as an empty string.
    #[test]
    fn a_null_string_reads_as_null() {
        assert_eq!(StrRead::of(None).expect("a null reads"), StrRead::Null);
    }

    /// A string register's text reads as its code units, an empty one as
    /// empty text.
    #[test]
    fn a_string_reads_as_its_text() {
        let text = PropertyValue::CreateString(&HSTRING::from("ab")).expect("a string value");
        assert_eq!(
            StrRead::of(Some(text)).expect("a string reads"),
            StrRead::Text(vec![u16::from(b'a'), u16::from(b'b')])
        );
        let empty = PropertyValue::CreateString(&HSTRING::new()).expect("an empty string value");
        assert_eq!(
            StrRead::of(Some(empty)).expect("an empty string reads"),
            StrRead::Text(Vec::new())
        );
    }

    /// Half of a character in an array is what the provider gave, not a
    /// replacement character.
    #[test]
    fn half_a_character_is_kept() {
        let half = PropertyValue::CreateString(&HSTRING::from_wide(&[0xd83d])).expect("a string");
        let read = Value::from_inspectable(Some(half)).expect("a string reads");
        assert!(
            matches!(&read, Value::String(units) if units == &[0xd83d]),
            "{read:?}"
        );
    }

    /// A value of another type in a string register is an error, never
    /// read as an empty string.
    #[test]
    fn a_value_of_another_type_is_an_error() {
        let number = PropertyValue::CreateInt32(7).expect("a number value");
        let error = StrRead::of(Some(number)).expect_err("a number is not a string");
        assert_eq!(
            error.code(),
            windows::Win32::Foundation::E_NOINTERFACE,
            "{error}"
        );
    }
}
