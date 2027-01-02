//! What a failed read of a cached property costs, said at each read, and a property's
//! value opened as the one kind that it has.

use verbatim_log::{self as log, Category};
use verbatim_protocol::peer::AppFailure;
use verbatim_windows_calls::api::uia::UiaPropertyId;

use crate::platform::{Call, CallError, CallErrorExt as _, GoneBy, Value};

/// `call` of what a property is made of, one that found it gone the
/// property's own failure, which leaves the element's others read.
pub(crate) fn alone<T>(call: Call<T>) -> Call<T> {
    call.map_err(|error| match error {
        CallError::Gone(GoneBy::Answer(code)) => CallError::Failed(AppFailure::Code(code)),
        CallError::Gone(GoneBy::Check) => CallError::Failed(AppFailure::Unreadable),
        CallError::Failed(_) | CallError::Refused | CallError::Defect | CallError::Missed(_) => {
            error
        }
    })
}

/// A cached property's read, not yet opened. NVDA catches the failure of some
/// properties and not of others, so each read says which it is by how it is
/// opened: [`Self::or_unset`], [`Self::or_taken_as`] or [`Self::or_fail`]. No `?` opens it, so a new
/// read does not compile until it says, as here:
///
/// ```
/// use verbatim_reading::platform::Call;
/// use verbatim_reading::values::{Asked, OpenedValue};
///
/// fn value(name: Asked) -> Call<OpenedValue> {
///     Ok(name.or_fail()?)
/// }
/// ```
#[derive(Debug)]
#[must_use]
pub struct Asked {
    property: UiaPropertyId,
    read: Call<Value>,
}

impl Asked {
    /// `read` of an element's cache for `property`. An element that went while its cache was
    /// filled leaves the failure of the property it went at there, whose other
    /// properties are read all the same, so that one property fails and never
    /// the whole read.
    pub(crate) fn new(property: UiaPropertyId, read: Call<Value>) -> Self {
        let read = alone(read);
        Self { property, read }
    }

    /// NVDA catches its failure: the property is taken as one with no value,
    /// logged here, and what is read of it goes on, to its next source where
    /// it has one.
    ///
    /// # Errors
    ///
    /// Those that say nothing of the property: a refusal, a defect or a miss.
    pub fn or_unset(self) -> Call<OpenedValue> {
        self.or_taken_as(Value::Absent)
    }

    /// [`Self::or_unset`], where NVDA goes on as if the property were `value`.
    ///
    /// # Errors
    ///
    /// As [`Self::or_unset`].
    pub fn or_taken_as(self, value: Value) -> Call<OpenedValue> {
        let Self { property, read } = self;
        let value = match read {
            Err(error @ CallError::Failed(_)) => {
                error.log_taken("a cached property, taken as its rule says");
                value
            }
            read => read?,
        };
        Ok(OpenedValue::of(property, value))
    }

    /// NVDA does not catch its failure, or has nothing else to read: what is
    /// read of the property fails with it.
    ///
    /// # Errors
    ///
    /// The read's own.
    pub fn or_fail(self) -> Call<OpenedValue> {
        let Self { property, read } = self;
        read.map(|value| OpenedValue::of(property, value))
    }
}

#[cfg(feature = "rig")]
impl Asked {
    /// The value as UI Automation gave it, whatever its kind, for a test of what the API
    /// answers.
    ///
    /// # Errors
    ///
    /// The read's own.
    pub fn as_given(self) -> Call<Value> {
        self.read
    }
}

/// A property's value, which the functions here alone open, each as the one kind that
/// its reader knows the property to have. A value of another kind is taken as lacking,
/// and logged with the property, since a property opened as the wrong kind would
/// otherwise never be said and nothing would tell why.
#[derive(Debug)]
pub struct OpenedValue {
    property: UiaPropertyId,
    value: Value,
}

impl OpenedValue {
    /// `value`, read of `property`.
    pub(crate) const fn of(property: UiaPropertyId, value: Value) -> Self {
        Self { property, value }
    }

    /// Whether the element gives the property none.
    pub(crate) const fn is_absent(&self) -> bool {
        matches!(self.value, Value::Absent)
    }

    /// None, for a value that is not of the kind it was opened as.
    fn lacking<T>(&self) -> Option<T> {
        if !self.is_absent() {
            log::handled!(
                Category::Uia,
                property = self.property.0,
                value = ?self.value,
                "a property's value is of another kind than it is read as; it is taken as lacking"
            );
        }
        None
    }
}

/// `opened`, when it is a flag.
pub(crate) fn flag_of(opened: &OpenedValue) -> Option<bool> {
    if let Value::Bool(flag) = opened.value {
        Some(flag)
    } else {
        opened.lacking()
    }
}

/// `opened`, when it is a whole number.
pub(crate) fn number_of(opened: &OpenedValue) -> Option<i32> {
    if let Value::I4(number) = opened.value {
        Some(number)
    } else {
        opened.lacking()
    }
}

/// `opened`, when it is a count.
pub(crate) fn count_of(opened: &OpenedValue) -> Option<u32> {
    number_of(opened).and_then(|count| u32::try_from(count).ok())
}

/// `opened`, when it is a real number.
pub(crate) fn real_of(opened: &OpenedValue) -> Option<f64> {
    if let Value::R8(number) = opened.value {
        Some(number)
    } else {
        opened.lacking()
    }
}

/// `opened`, when it is an array of whole numbers.
pub(crate) fn numbers_of(opened: OpenedValue) -> Option<Vec<i32>> {
    if let Value::I4s(numbers) = opened.value {
        Some(numbers)
    } else {
        opened.lacking()
    }
}

/// `opened`, when it is an array of real numbers.
pub(crate) fn reals_of(opened: OpenedValue) -> Option<Vec<f64>> {
    if let Value::R8s(numbers) = opened.value {
        Some(numbers)
    } else {
        opened.lacking()
    }
}

/// `opened`, when it is a text, an empty one included.
pub(crate) fn given_text(opened: OpenedValue) -> Option<String> {
    if let Value::Text(text) = opened.value {
        Some(text)
    } else {
        opened.lacking()
    }
}

/// `opened` as a text that no element is without, empty for one that gives
/// none: NVDA's getters answer a name, a description, an automation id, a
/// class name, a framework and a provider description so
/// (`NVDAObjects/UIA/__init__.py` 1851 to 1891).
pub(crate) fn text_of(opened: OpenedValue) -> String {
    given_text(opened).unwrap_or_default()
}
