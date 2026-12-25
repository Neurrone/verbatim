//! What a failed read of a cached property costs, said at each read.

use verbatim_protocol::peer::AppFailure;

use crate::platform::{Call, CallError, CallErrorExt as _, GoneBy, Value};

/// `call` of what a property is made of, one that found it gone the
/// property's own failure, which leaves the element's others read.
pub(super) fn alone<T>(call: Call<T>) -> Call<T> {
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
/// read does not compile until it says:
///
/// ```compile_fail,E0277
/// use verbatim_reader_rules_rewrite::platform::{Call, Value};
/// use verbatim_reader_rules_rewrite::values::Asked;
///
/// fn value(name: Asked) -> Call<Value> {
///     Ok(name?)
/// }
/// ```
///
/// ```
/// use verbatim_reader_rules_rewrite::platform::{Call, Value};
/// use verbatim_reader_rules_rewrite::values::Asked;
///
/// fn value(name: Asked) -> Call<Value> {
///     Ok(name.or_fail()?)
/// }
/// ```
#[derive(Debug)]
#[must_use]
pub struct Asked(Call<Value>);

impl Asked {
    /// `read` of an element's cache. An element that went while its cache was
    /// filled leaves the failure of the property it went at there, whose other
    /// properties are read all the same, so that one property fails and never
    /// the whole read.
    pub(crate) fn new(read: Call<Value>) -> Self {
        Self(alone(read))
    }

    /// NVDA catches its failure: the property is taken as one with no value,
    /// logged here, and what is read of it goes on, to its next source where
    /// it has one.
    ///
    /// # Errors
    ///
    /// Those that say nothing of the property: a refusal, a defect or a miss.
    pub fn or_unset(self) -> Call<Value> {
        self.or_taken_as(Value::Absent)
    }

    /// [`Self::or_unset`], where NVDA goes on as if the property were `value`.
    ///
    /// # Errors
    ///
    /// As [`Self::or_unset`].
    pub fn or_taken_as(self, value: Value) -> Call<Value> {
        match self.0 {
            Err(error @ CallError::Failed(_)) => {
                error.log_taken("a cached property, taken as its rule says");
                Ok(value)
            }
            read => read,
        }
    }

    /// NVDA does not catch its failure, or has nothing else to read: what is
    /// read of the property fails with it.
    ///
    /// # Errors
    ///
    /// The read's own.
    pub fn or_fail(self) -> Call<Value> {
        self.0
    }
}
