//! The parse half of every call a reader makes: what a raw answer, as the Windows platform's raw half
//! receives it and a recording holds it, means. The live platform and the
//! replay's both parse through here, so one function per rule decides for
//! both: a `VARIANT` into a [`Value`], a failed call's code and its gate's
//! reading into a [`CallError`], and whether a code says a UI Automation
//! element or an MSAA object is gone, each API by its own codes
//! (ADR 0005, "Calls that reach another application").

use verbatim_log::{self as log, Category};
use verbatim_protocol::peer::AppFailure;
use verbatim_protocol::peer::end::ReaderEnd;
use verbatim_windows_calls::api::{ProcessApi, Witnessed};
use verbatim_windows_calls::ended::{RunState, run_state};
use verbatim_windows_calls::raw::{Raw, RawAnswer};

pub use verbatim_windows_calls::failure::{Api, failure};

use crate::platform::{CallError, Value};
use crate::shell::Stop;
use verbatim_window_facts::answers::{ExeName, exe_name};

/// `VT_EMPTY`.
const VT_EMPTY: u16 = 0;
/// `VT_I4`.
const VT_I4: u16 = 3;
/// `VT_R8`.
const VT_R8: u16 = 5;
/// `VT_BSTR`.
const VT_BSTR: u16 = 8;
/// `VT_BOOL`.
const VT_BOOL: u16 = 11;
/// `VT_UNKNOWN`.
const VT_UNKNOWN: u16 = 13;
/// `VT_ARRAY`.
const VT_ARRAY: u16 = 0x2000;

/// The trait's value of what a call answered, `raw` being the `VARIANT` as
/// its raw half wrote it.
///
/// # Errors
///
/// [`CallError::Failed`] with [`AppFailure::Unreadable`] for a value of a
/// type no reader reads, or a raw answer that is no `VARIANT`.
pub fn value(raw: &Raw) -> Result<Value, CallError> {
    new_value(raw).map_err(CallError::Failed)
}

/// The value `raw` is, for one that is not a call's whole answer, such as a text
/// attribute's: as [`value`], but only a value of a type no reader reads fails.
///
/// # Errors
///
/// [`AppFailure::Unreadable`] for a value of a type no reader reads.
pub fn new_value(raw: &Raw) -> Result<Value, AppFailure> {
    let Raw::Variant(variant) = raw else {
        log::handled!(Category::Msaa, ?raw, "a value that is no VARIANT");
        return Err(AppFailure::Unreadable);
    };
    let RawAnswer { vt, v } = &**variant;
    let vt = *vt;
    let parsed = match v {
        Raw::Null if vt == VT_EMPTY || vt == VT_UNKNOWN => Some(Value::Absent),
        Raw::NotSupported if vt == VT_UNKNOWN => Some(Value::Absent),
        Raw::Mixed if vt == VT_UNKNOWN => Some(Value::Mixed),
        Raw::Bool(value) if vt == VT_BOOL => Some(Value::Bool(*value)),
        Raw::Int(value) if vt == VT_I4 => i32::try_from(*value).ok().map(Value::I4),
        Raw::Float(value) if vt == VT_R8 => Some(Value::R8(value.value())),
        Raw::Str(text) if vt == VT_BSTR => Some(Value::Text(text.lossy())),
        Raw::List(items) if vt == VT_ARRAY | VT_I4 => ints(items).map(Value::I4s),
        Raw::List(items) if vt == VT_ARRAY | VT_R8 => floats(items).map(Value::R8s),
        // A type no reader reads, an object of its own among them, or a
        // payload its type does not hold.
        Raw::Null
        | Raw::NotSupported
        | Raw::Mixed
        | Raw::Bool(_)
        | Raw::Int(_)
        | Raw::Float(_)
        | Raw::Str(_)
        | Raw::List(_)
        | Raw::Uint(_)
        | Raw::Object(_)
        | Raw::Hresult(_)
        | Raw::Variant(_)
        | Raw::Operand(_)
        | Raw::Unrecognized => {
            log::handled!(
                Category::Msaa,
                vt,
                ?v,
                "a value of a type the readers do not read"
            );
            None
        }
    };
    parsed.ok_or(AppFailure::Unreadable)
}

/// A text attribute's value.
#[derive(Clone, Debug, PartialEq)]
pub enum Attribute {
    /// A value a reader reads, [`Value::Absent`] where the provider supports
    /// none.
    Value(Value),
    /// An object, such as the range a link leads to.
    Object,
    /// A value of a type no reader reads.
    Unreadable,
}

/// A text attribute's value from its raw one.
#[must_use]
pub fn attribute(raw: &Raw) -> Attribute {
    if let Raw::Variant(variant) = raw
        && variant.vt == VT_UNKNOWN
        && matches!(variant.v, Raw::Object(_) | Raw::Unrecognized)
    {
        return Attribute::Object;
    }
    new_value(raw).map_or(Attribute::Unreadable, Attribute::Value)
}

/// A list of 32-bit integers, `None` if any item is not one.
fn ints(items: &[Raw]) -> Option<Vec<i32>> {
    items
        .iter()
        .map(|item| {
            if let Raw::Int(value) = item {
                i32::try_from(*value).ok()
            } else {
                None
            }
        })
        .collect()
}

/// A list of doubles, `None` if any item is not one.
fn floats(items: &[Raw]) -> Option<Vec<f64>> {
    items
        .iter()
        .map(|item| {
            if let Raw::Float(value) = item {
                Some(value.value())
            } else {
                None
            }
        })
        .collect()
}

#[cfg(test)]
mod tests;

/// Why an outpost could not hold the program's run it was assigned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unheld {
    /// Its run has ended, or its process is another run.
    Gone,
    /// Windows refused the opening.
    Refused,
    /// A call failed, with its `HRESULT`.
    Failed(i32),
    /// A read the recording does not hold, which only the replay gives.
    Missed(verbatim_windows_calls::api::Missed),
}

impl Unheld {
    /// How the outpost's root stops: it ends as `ProgramGone` for a run that
    /// has ended, as when the program exits and its id is given to another
    /// process while the outpost starts, and as `StartFailed` for one not
    /// opened, since Core opened the same run just before and it may still
    /// run. A read the recording does not hold is no end of the outpost's
    /// ([`Stop::Unread`]).
    #[must_use]
    pub const fn stop(self) -> Stop {
        match self {
            Self::Gone => Stop::Ends(ReaderEnd::ProgramGone),
            Self::Refused | Self::Failed(_) => Stop::Ends(ReaderEnd::StartFailed),
            Self::Missed(missed) => Stop::Unread(missed),
        }
    }
}

/// The file name of the program an outpost holds as `held`, read once for
/// its log and as the program's name; one Windows does not give is [`ExeName::Unread`].
///
/// # Errors
///
/// A read the recording does not hold, a replay's alone.
pub fn held_exe<A: ProcessApi + Witnessed>(
    api: &mut A,
    held: &A::Process,
) -> Result<ExeName, verbatim_windows_calls::api::Missed> {
    exe_name(api, held).map_err(Into::into)
}

/// Holds the program's run an outpost was assigned, `run`, by the one rule
/// for "ended": the process, opened, which the outpost holds for its life,
/// so that the run's id names no other process.
///
/// # Errors
///
/// Why it is not held.
pub fn hold_run<A: ProcessApi + Witnessed>(
    api: &mut A,
    run: verbatim_protocol::peer::ProcessRun,
) -> Result<A::Process, Unheld> {
    match run_state(api, run.pid, run.created) {
        Ok(RunState::Runs(process)) => Ok(process),
        Ok(RunState::Ended) => Err(Unheld::Gone),
        Ok(RunState::Refused) => Err(Unheld::Refused),
        Ok(RunState::Failed(code)) => Err(Unheld::Failed(code)),
        Err(miss) => Err(Unheld::Missed(miss.into())),
    }
}
