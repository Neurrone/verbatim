//! Why a call into an application has no answer ([`CallError`]), decoded
//! once, where the call was made, from the code it failed with: the one
//! error of the wrapper crates and the readers, so that the gate's refusal,
//! a subject gone and a failure are apart from the start and no caller
//! compares a code to tell them apart (ADR 0005, "Calls that reach another application").

use std::fmt;
use std::num::NonZeroI32;

use serde::{Deserialize, Serialize};

use crate::api::Missed;
use crate::gone::{msaa_gone, uia_gone};

/// A call's answer.
pub type Call<T> = Result<T, CallError>;

/// Why a call has no answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub enum CallError {
    /// What it was made on is no longer there, with what told it.
    Gone(GoneBy),
    /// It failed, so: an application's own `E_ABORT` included, since the
    /// gate refuses before a call and never by its answer.
    Failed(AppFailure),
    /// It was not made: its worker was abandoned, so it makes no further
    /// call into the application. No fact about the application, so no
    /// step takes it for one, and no message carries it. Only the readers'
    /// gate says it, in their `Platform`: no wrapper in `verbatim-uia` or
    /// `verbatim-ia2` does, though their calls answer this type too, since
    /// one type for both is worth more than a wrapper's unable to say it
    /// (Claude, 2026-12-16).
    Refused,
    /// Verbatim broke its own rule, logged as a defect where it
    /// was found.
    Defect,
    /// The replay's recording does not answer the call, which its source
    /// listed, so the replay fails. No fact about the application, so no
    /// step takes it for one. Never live: it holds a [`Missed`], which only
    /// the replay makes.
    Missed(#[serde(skip)] Missed),
}

/// A call's failure as its line writes it.
#[derive(Deserialize)]
enum Written {
    Gone(GoneBy),
    Failed(AppFailure),
    Refused,
    Defect,
    Missed(#[serde(skip)] ()),
}

/// Read back from a recorded hand-off a replay delivers from its content.
/// A [`CallError::Missed`] is refused, since no live line holds one.
impl<'de> Deserialize<'de> for CallError {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        use serde::de::Error as _;
        match Written::deserialize(deserializer)? {
            Written::Failed(failure) => Ok(Self::Failed(failure)),
            Written::Refused => Ok(Self::Refused),
            Written::Defect => Ok(Self::Defect),
            Written::Gone(by) => Ok(Self::Gone(by)),
            Written::Missed(()) => Err(D::Error::custom("a replay's miss")),
        }
    }
}

impl From<Missed> for CallError {
    fn from(miss: Missed) -> Self {
        Self::Missed(miss)
    }
}

/// What told that a call's subject is gone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GoneBy {
    /// The call, which failed with this code.
    Answer(FailureCode),
    /// A look at the subject itself, such as Windows naming no such window.
    Check,
}

/// A call refused because its worker was abandoned.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Abandoned;

impl fmt::Display for Abandoned {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str("the worker was abandoned; no call is made")
    }
}

impl std::error::Error for Abandoned {}

impl CallError {
    /// The code the call failed with, 0 for a failure that gave none:
    /// `None` where no call answered one.
    #[must_use]
    pub const fn code(self) -> Option<i32> {
        match self {
            Self::Gone(GoneBy::Answer(code)) => Some(code.get()),
            Self::Failed(failure) => Some(failure.code()),
            Self::Gone(GoneBy::Check) | Self::Refused | Self::Defect | Self::Missed(_) => None,
        }
    }
}

impl fmt::Display for CallError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Gone(GoneBy::Answer(code)) => write!(formatter, "gone: {code:?}"),
            Self::Gone(GoneBy::Check) => formatter.write_str("gone"),
            Self::Failed(AppFailure::TimedOut) => formatter.write_str("timed out"),
            Self::Failed(AppFailure::Unreadable) => {
                formatter.write_str("failed with no failure code, or an unreadable answer")
            }
            Self::Failed(AppFailure::Code(code)) => write!(formatter, "failed: {code:?}"),
            Self::Refused => write!(formatter, "refused: {Abandoned}"),
            Self::Defect => formatter.write_str("a defect of Verbatim's own, logged where found"),
            Self::Missed(_) => formatter.write_str("missed: the recording does not answer it"),
        }
    }
}

impl std::error::Error for CallError {}

/// The API a call was made through, which decides which codes say its
/// subject is gone.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Api {
    /// UI Automation.
    Uia,
    /// MSAA.
    Msaa,
}

/// What `code`, a failed call of `api`'s, says: gone when the API's codes
/// say its subject is; else the application's failure, by its code.
#[must_use]
pub fn failure(api: Api, code: i32) -> CallError {
    let gone = match api {
        Api::Uia => uia_gone(code),
        Api::Msaa => msaa_gone(code),
    };
    match FailureCode::try_from(code) {
        Ok(code) if gone => CallError::Gone(GoneBy::Answer(code)),
        Ok(_) | Err(NotAFailure(_)) => CallError::Failed(AppFailure::of_code(code)),
    }
}

/// How an application's call failed, decoded once where the reader made
/// the call.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum AppFailure {
    /// UI Automation's transaction timeout: a busy provider said nothing.
    TimedOut,
    /// The call answered with what the reader cannot use, or reported a
    /// failure with no failure code.
    Unreadable,
    /// It failed with this code.
    Code(FailureCode),
}

impl AppFailure {
    /// The failure a call's error code says: [`Self::TimedOut`] for UI
    /// Automation's timeout, [`Self::Code`] for any other failure code, and
    /// [`Self::Unreadable`] for zero or a success code, which name no
    /// failure. An `AppFailure` is made from a code only here.
    #[must_use]
    pub fn of_code(code: i32) -> Self {
        if code == UIA_E_TIMEOUT {
            return Self::TimedOut;
        }
        FailureCode::try_from(code).map_or(Self::Unreadable, Self::Code)
    }

    /// The code it was decoded from, 0 for [`Self::Unreadable`]: what a
    /// recording of the call holds.
    #[must_use]
    pub const fn code(self) -> i32 {
        match self {
            Self::TimedOut => UIA_E_TIMEOUT,
            Self::Unreadable => 0,
            Self::Code(code) => code.get(),
        }
    }
}

/// A failure's `HRESULT`: negative, by its parse, so that no success code
/// stands for a failure. Its `Debug` writes its name, when [`NAMED`] lists
/// it, and its hexadecimal code.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "i32", into = "i32")]
pub struct FailureCode(NonZeroI32);

impl FailureCode {
    /// The code.
    #[must_use]
    pub const fn get(self) -> i32 {
        self.0.get()
    }

    /// Its name in Microsoft's headers, `None` for a code [`NAMED`] does
    /// not list.
    #[must_use]
    pub fn name(self) -> Option<&'static str> {
        let mut named = NAMED.iter();
        named
            .find(|(code, _)| *code == self.get())
            .map(|(_, name)| *name)
    }
}

/// A code that names no failure: zero or a success code.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotAFailure(pub i32);

impl fmt::Display for NotAFailure {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let code = self.0.cast_unsigned();
        write!(formatter, "{code:#010X} is not a failure code")
    }
}

impl std::error::Error for NotAFailure {}

impl TryFrom<i32> for FailureCode {
    type Error = NotAFailure;

    fn try_from(code: i32) -> Result<Self, NotAFailure> {
        NonZeroI32::new(code)
            .filter(|code| code.get() < 0)
            .map(Self)
            .ok_or(NotAFailure(code))
    }
}

impl From<FailureCode> for i32 {
    fn from(code: FailureCode) -> Self {
        code.get()
    }
}

impl fmt::Debug for FailureCode {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        let code = self.get().cast_unsigned();
        match self.name() {
            Some(name) => write!(formatter, "{name} ({code:#010X})"),
            None => write!(formatter, "{code:#010X}"),
        }
    }
}

/// UI Automation's transaction timeout, which [`AppFailure::TimedOut`]
/// names.
const UIA_E_TIMEOUT: i32 = 0x8013_1505_u32.cast_signed();

/// The codes a log names, each with its name in Microsoft's headers: the
/// only list of codes in the readers and the model. Two names share a code
/// with another and are not listed again: `EVENT_E_ALL_SUBSCRIBERS_FAILED`
/// is `UIA_E_ELEMENTNOTAVAILABLE`'s code, and `ERROR_ACCESS_DENIED` as an
/// `HRESULT` is `E_ACCESSDENIED`.
pub const NAMED: &[(i32, &str)] = &[
    (UIA_E_TIMEOUT, "UIA_E_TIMEOUT"),
    (0x8004_0201_u32.cast_signed(), "UIA_E_ELEMENTNOTAVAILABLE"),
    (0x8000_4004_u32.cast_signed(), "E_ABORT"),
    (0x8007_0005_u32.cast_signed(), "E_ACCESSDENIED"),
    (0x8000_4005_u32.cast_signed(), "E_FAIL"),
    (0x8007_0057_u32.cast_signed(), "E_INVALIDARG"),
    (0x8000_4002_u32.cast_signed(), "E_NOINTERFACE"),
    (0x8000_4001_u32.cast_signed(), "E_NOTIMPL"),
    (0x8004_01FD_u32.cast_signed(), "CO_E_OBJNOTCONNECTED"),
    (0x8001_0002_u32.cast_signed(), "RPC_E_CALL_CANCELED"),
    (0x8001_0001_u32.cast_signed(), "RPC_E_CALL_REJECTED"),
    (0x8001_0108_u32.cast_signed(), "RPC_E_DISCONNECTED"),
    (0x8001_0007_u32.cast_signed(), "RPC_E_SERVER_DIED"),
    (0x8001_0012_u32.cast_signed(), "RPC_E_SERVER_DIED_DNE"),
    (0x8007_06BE_u32.cast_signed(), "RPC_S_CALL_FAILED"),
    (0x8007_06BF_u32.cast_signed(), "RPC_S_CALL_FAILED_DNE"),
    (0x8007_06BA_u32.cast_signed(), "RPC_S_SERVER_UNAVAILABLE"),
    (0x8007_05B4_u32.cast_signed(), "ERROR_TIMEOUT"),
];

#[cfg(test)]
mod tests {
    use super::{Api, AppFailure, CallError, FailureCode, GoneBy, NAMED, NotAFailure, failure};
    use crate::gone::{RPC_E_DISCONNECTED, RPC_S_SERVER_UNAVAILABLE};

    /// Every named code but the timeout is a `Code`, the timeout is
    /// `TimedOut`, an unnamed failure code is a `Code` too, and zero or a
    /// success code names no failure, so is `Unreadable`.
    #[test]
    fn a_code_decodes_to_its_kind() {
        for &(code, name) in NAMED {
            let expected = if name == "UIA_E_TIMEOUT" {
                AppFailure::TimedOut
            } else {
                AppFailure::Code(FailureCode::try_from(code).expect("a failure code"))
            };
            assert_eq!(AppFailure::of_code(code), expected, "{name}");
        }
        let unnamed = 0x8000_FFFF_u32.cast_signed();
        assert_eq!(
            AppFailure::of_code(unnamed),
            AppFailure::Code(FailureCode::try_from(unnamed).expect("a failure code"))
        );
        assert_eq!(AppFailure::of_code(0), AppFailure::Unreadable);
        assert_eq!(AppFailure::of_code(1), AppFailure::Unreadable);
    }

    /// A code parses only when it is a failure's, and its `Debug` names a
    /// named code beside its hexadecimal code, and writes another's alone.
    #[test]
    fn a_failure_code_is_negative_and_shows_its_name() {
        assert_eq!(FailureCode::try_from(0), Err(NotAFailure(0)));
        assert_eq!(FailureCode::try_from(5), Err(NotAFailure(5)));
        let denied = FailureCode::try_from(0x8007_0005_u32.cast_signed()).expect("a failure");
        assert_eq!(format!("{denied:?}"), "E_ACCESSDENIED (0x80070005)");
        let unnamed = FailureCode::try_from(0x8000_FFFF_u32.cast_signed()).expect("a failure");
        assert_eq!(format!("{unnamed:?}"), "0x8000FFFF");
    }

    /// A code on the wire is parsed again as it is read, so a message
    /// cannot carry a success code as a failure.
    #[test]
    fn a_success_code_does_not_parse_from_the_wire() {
        let denied = FailureCode::try_from(0x8007_0005_u32.cast_signed()).expect("a failure");
        let wire = serde_json::to_string(&denied).expect("serialized");
        let back: FailureCode = serde_json::from_str(&wire).expect("parsed");
        assert_eq!(back, denied);
        assert!(serde_json::from_str::<FailureCode>("0").is_err());
        assert!(serde_json::from_str::<FailureCode>("5").is_err());
    }

    /// No code is listed twice, so each code's name is the one it shows.
    #[test]
    fn no_code_is_named_twice() {
        for (place, (code, name)) in NAMED.iter().enumerate() {
            let again = NAMED
                .iter()
                .skip(place + 1)
                .find(|(other, _)| other == code);
            assert_eq!(again, None, "{name}");
        }
    }

    /// An application's own `E_ABORT` is its failure, with its code, and
    /// never the gate's refusal, which has none.
    #[test]
    fn an_applications_abort_is_not_a_refusal() {
        let abort = 0x8000_4004_u32.cast_signed();
        for api in [Api::Uia, Api::Msaa] {
            let answered = failure(api, abort);
            assert_eq!(answered, CallError::Failed(AppFailure::of_code(abort)));
            assert_eq!(answered.code(), Some(abort));
            assert_eq!(answered.to_string(), "failed: E_ABORT (0x80004004)");
        }
        assert_eq!(CallError::Refused.code(), None);
    }

    /// Every failed call's error gives back the code it was decoded from,
    /// which a recording holds, through either API.
    #[test]
    fn a_failed_calls_error_gives_its_code_back() {
        for api in [Api::Uia, Api::Msaa] {
            for code in NAMED.iter().map(|(code, _)| *code).chain([0, i32::MIN]) {
                assert_eq!(failure(api, code).code(), Some(code), "{api:?} {code:#x}");
            }
        }
    }

    /// A subject gone is told by each API's own codes and keeps the code,
    /// which a recorded hand-off writes, and every error a live line holds
    /// reads back as it was; a replay's miss does not.
    #[test]
    fn a_gone_subject_keeps_its_code_and_reads_back_with_it() {
        let gone = failure(Api::Msaa, RPC_E_DISCONNECTED);
        let code = FailureCode::try_from(RPC_E_DISCONNECTED).expect("a failure");
        assert_eq!(gone, CallError::Gone(GoneBy::Answer(code)));
        assert!(matches!(
            failure(Api::Uia, RPC_S_SERVER_UNAVAILABLE),
            CallError::Gone(GoneBy::Answer(_))
        ));
        assert!(matches!(
            failure(Api::Msaa, RPC_S_SERVER_UNAVAILABLE),
            CallError::Failed(_)
        ));
        let written = |error| serde_json::to_string(&error).expect("serialized");
        assert_eq!(written(gone), "{\"Gone\":{\"Answer\":-2147417848}}");
        assert_eq!(
            written(CallError::Gone(GoneBy::Check)),
            "{\"Gone\":\"Check\"}"
        );
        assert_eq!(
            written(CallError::Failed(AppFailure::TimedOut)),
            "{\"Failed\":\"TimedOut\"}"
        );
        for error in [
            gone,
            CallError::Gone(GoneBy::Check),
            CallError::Failed(AppFailure::TimedOut),
            CallError::Refused,
            CallError::Defect,
        ] {
            let read = serde_json::from_str::<CallError>(&written(error));
            assert_eq!(read.expect("a live line's error reads back"), error);
        }
        assert!(serde_json::from_str::<CallError>("\"Missed\"").is_err());
    }
}
