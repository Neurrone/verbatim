//! The parse half of every call a reader makes (`docs/design/recording.md`,
//! section 3.1): what a raw answer, as the Windows platform's raw half
//! receives it and a recording holds it, means. The live platform and the
//! replay's both parse through here, so one function per rule decides for
//! both: a `VARIANT` into a [`Value`], a failed call's code and its gate's
//! reading into a [`CallError`], and whether a code says a UI Automation
//! element or an MSAA object is gone, each API by its own codes
//! (`docs/design/failed-calls.md`, "The codes").

use verbatim_model::peer::AppFailure;
use verbatim_raw::raw::{Raw, RawAnswer};

use crate::platform::{CallError, Value};

/// `E_ABORT`, the code the call gate fails a refused call with, which an
/// application may also answer of its own accord.
pub const E_ABORT: i32 = 0x8000_4004_u32.cast_signed();

/// `UIA_E_ELEMENTNOTAVAILABLE`.
const UIA_E_ELEMENTNOTAVAILABLE: i32 = 0x8004_0201_u32.cast_signed();
/// `RPC_E_DISCONNECTED`.
const RPC_E_DISCONNECTED: i32 = 0x8001_0108_u32.cast_signed();
/// `CO_E_OBJNOTCONNECTED`.
const CO_E_OBJNOTCONNECTED: i32 = 0x8004_01FD_u32.cast_signed();
/// `RPC_E_SERVER_DIED`.
const RPC_E_SERVER_DIED: i32 = 0x8001_0007_u32.cast_signed();
/// `RPC_E_SERVER_DIED_DNE`.
const RPC_E_SERVER_DIED_DNE: i32 = 0x8001_0012_u32.cast_signed();
/// `RPC_S_SERVER_UNAVAILABLE`, as an `HRESULT`: what a call answers once
/// the provider's process has exited.
const RPC_S_SERVER_UNAVAILABLE: i32 = 0x8007_06BA_u32.cast_signed();
/// `RPC_S_CALL_FAILED`, as an `HRESULT`.
const RPC_S_CALL_FAILED: i32 = 0x8007_06BE_u32.cast_signed();
/// `RPC_S_CALL_FAILED_DNE`, as an `HRESULT`.
const RPC_S_CALL_FAILED_DNE: i32 = 0x8007_06BF_u32.cast_signed();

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

/// The API a call was made through, which decides which codes say its
/// subject is gone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Api {
    /// UI Automation.
    Uia,
    /// MSAA.
    Msaa,
}

/// Whether a failed UI Automation call's `code` says the element itself is
/// gone: UI Automation reports it no longer available, or the provider's
/// process or proxy has disconnected or become unreachable. Any other
/// failure, a timeout from a busy provider above all, says nothing about
/// whether the element is still alive.
#[must_use]
pub fn uia_gone(code: i32) -> bool {
    [
        UIA_E_ELEMENTNOTAVAILABLE,
        RPC_E_DISCONNECTED,
        CO_E_OBJNOTCONNECTED,
        RPC_E_SERVER_DIED,
        RPC_E_SERVER_DIED_DNE,
        RPC_S_SERVER_UNAVAILABLE,
        RPC_S_CALL_FAILED,
        RPC_S_CALL_FAILED_DNE,
    ]
    .contains(&code)
}

/// Whether a failed MSAA call's `code` says the object's process or the
/// object itself has gone. MSAA's `RPC_S_SERVER_UNAVAILABLE` is a failure
/// and not gone (`docs/design/failed-calls.md`, "The codes").
#[must_use]
pub fn msaa_gone(code: i32) -> bool {
    [
        RPC_E_DISCONNECTED,
        CO_E_OBJNOTCONNECTED,
        RPC_E_SERVER_DIED,
        RPC_E_SERVER_DIED_DNE,
    ]
    .contains(&code)
}

impl Api {
    /// Whether `code` says the call's subject is gone, by this API's codes.
    #[must_use]
    pub fn gone(self, code: i32) -> bool {
        match self {
            Self::Uia => uia_gone(code),
            Self::Msaa => msaa_gone(code),
        }
    }
}

/// What a failed call of `api` says, decoded once for every call into an
/// application: refused when the code is the gate's `E_ABORT` and `gate`,
/// the calling thread's one reading of its gate, says the gate is dead,
/// since an application may answer `E_ABORT` itself; gone when the API's
/// codes say its subject is; else the application's failure, by its code.
/// `gate` is read only for `E_ABORT`.
pub fn failure(api: Api, code: i32, gate: impl FnOnce() -> bool) -> CallError {
    if code == E_ABORT && gate() {
        CallError::Refused
    } else if api.gone(code) {
        CallError::Gone
    } else {
        CallError::Failed(AppFailure::of_code(code))
    }
}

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

/// A property's new value as a change event gives it: as [`value`], but
/// for no call, so only a value of a type no reader reads fails.
///
/// # Errors
///
/// [`AppFailure::Unreadable`] for a value of a type no reader reads.
pub fn new_value(raw: &Raw) -> Result<Value, AppFailure> {
    let Raw::Variant(variant) = raw else {
        tracing::debug!(?raw, "a value that is no VARIANT");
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
        | Raw::Bytes(_)
        | Raw::Object(_)
        | Raw::Hresult(_)
        | Raw::Variant(_)
        | Raw::Operand(_)
        | Raw::Unrecognized => {
            tracing::debug!(vt, ?v, "a value of a type the readers do not read");
            None
        }
    };
    parsed.ok_or(AppFailure::Unreadable)
}

/// What a property that names elements answered
/// ([`crate::platform::Platform::elements`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Named {
    /// No value: it names none.
    None,
    /// This many elements, by their recording ids in the raw answer.
    Elements(usize),
}

/// What a property that names elements answered, `raw` being its raw half's
/// answer: the list of the elements' ids where the value was an element or
/// an element array, else the `VARIANT`.
///
/// # Errors
///
/// [`CallError::Failed`] with [`AppFailure::Unreadable`] for any other
/// value, which no reader can use where elements are named.
pub fn named_elements(raw: &Raw) -> Result<Named, CallError> {
    match raw {
        Raw::List(items) => Ok(Named::Elements(items.len())),
        Raw::Variant(_) => match value(raw)? {
            Value::Absent => Ok(Named::None),
            Value::Bool(_)
            | Value::I4(_)
            | Value::R8(_)
            | Value::Text(_)
            | Value::I4s(_)
            | Value::R8s(_)
            | Value::Mixed => Err(CallError::Failed(AppFailure::Unreadable)),
        },
        Raw::Int(_)
        | Raw::Uint(_)
        | Raw::Float(_)
        | Raw::Bool(_)
        | Raw::Str(_)
        | Raw::Bytes(_)
        | Raw::Object(_)
        | Raw::Hresult(_)
        | Raw::Operand(_)
        | Raw::Null
        | Raw::NotSupported
        | Raw::Mixed
        | Raw::Unrecognized => Err(CallError::Failed(AppFailure::Unreadable)),
    }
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

pub mod windows;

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
    /// A read the recording does not answer, which only the replay gives
    /// and it lists.
    Missed,
}

impl Unheld {
    /// How the outpost ends: `ProgramGone` for a run that has ended, as when
    /// the program exits and its id is given to another process while the
    /// outpost starts; `StartFailed` otherwise, since Core opened the same
    /// run just before and it may still run (`docs/design/protocol.md`,
    /// change 6).
    #[must_use]
    pub const fn end(self) -> verbatim_model::peer::end::ReaderEnd {
        match self {
            Self::Gone => verbatim_model::peer::end::ReaderEnd::ProgramGone,
            Self::Refused | Self::Failed(_) | Self::Missed => {
                verbatim_model::peer::end::ReaderEnd::StartFailed
            }
        }
    }
}

/// Holds the program's run an outpost was assigned, `run`, by the one rule
/// for "ended": the process, opened, which the outpost holds for its life,
/// so that the run's id names no other process.
///
/// # Errors
///
/// Why it is not held.
pub fn hold_run<A: verbatim_raw::api::ProcessApi>(
    api: &mut A,
    run: verbatim_model::peer::ProcessRun,
) -> Result<A::Process, Unheld> {
    match windows::run_state(api, run) {
        Ok(windows::RunState::Runs(process)) => Ok(process),
        Ok(windows::RunState::Ended) => Err(Unheld::Gone),
        Ok(windows::RunState::Refused) => Err(Unheld::Refused),
        Ok(windows::RunState::Failed(code)) => Err(Unheld::Failed(code)),
        Err(miss) => {
            let verbatim_raw::api::Missed = miss.into();
            Err(Unheld::Missed)
        }
    }
}
