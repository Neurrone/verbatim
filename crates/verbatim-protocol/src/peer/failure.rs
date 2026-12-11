//! Why a request, or one step of it, has no answer: one small type per
//! question, each holding only what that question can produce
//! (`docs/design/rewrite/design.md`, "Parsing at the boundary"), and why an
//! application's call failed (`books/dev/src/reference/crates/verbatim-model.md`, "The rewrite's messages").

use std::fmt;
use std::num::NonZeroI32;

use serde::{Deserialize, Serialize};

use super::batch::StepRefusal;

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
    /// failure. The readers make an `AppFailure` from a code only here.
    #[must_use]
    pub fn of_code(code: i32) -> Self {
        if code == UIA_E_TIMEOUT {
            return Self::TimedOut;
        }
        FailureCode::try_from(code).map_or(Self::Unreadable, Self::Code)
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

/// Why a call has no answer, as a message carries it: a refusal of
/// Verbatim's own never crosses, since the reader that refused it stops
/// the run there.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum NoAnswer {
    /// What it was made on is no longer there.
    Gone,
    /// It failed, so.
    Failed(AppFailure),
    /// The reader broke its own rule, logged on its defect target where it
    /// was found.
    Defect,
}

/// Why a step failed: what [`StepFailed::Failed`] and a step's failed
/// outcome carry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Failure {
    /// A call failed, so.
    Call(AppFailure),
    /// An act was not made: its request's deadline had passed.
    PastDue,
    /// A text read the application answered with no unit
    /// (`docs/design/protocol.md`, the text read's units).
    NoUnit,
    /// Verbatim broke its own rule, logged on its defect target where it
    /// was found.
    Defect,
}

/// Why a request has no result.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unanswered {
    /// What it names is gone.
    NotThere,
    /// The application did not respond.
    NotResponding,
    /// The user left what it was about, and it held up something newer.
    Left,
    /// Its reader ended.
    ReaderEnded,
    /// The request or its answer broke the protocol: a peer refused it as
    /// malformed or unsupported, its answer did not parse, or Core refused its
    /// own plan unsent. Each is logged as a defect.
    Malformed,
}

/// Why one step has no answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StepFailed {
    /// What it names is gone, or it names the answer of a step that was not
    /// run.
    NotThere,
    /// It failed, so.
    Failed(Failure),
    /// What was asked cannot do it.
    Refused(StepRefusal),
}

/// Why a lone step, or an event's element, could not be read: its request
/// had no result, or its one step no answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NotRead {
    /// The request had no result.
    Unanswered(Unanswered),
    /// Its step had no answer.
    Step(StepFailed),
}

impl From<Unanswered> for NotRead {
    fn from(why: Unanswered) -> Self {
        Self::Unanswered(why)
    }
}

impl From<StepFailed> for NotRead {
    fn from(why: StepFailed) -> Self {
        Self::Step(why)
    }
}

#[cfg(test)]
mod tests {
    use super::{AppFailure, FailureCode, NAMED, NotAFailure};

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
}
