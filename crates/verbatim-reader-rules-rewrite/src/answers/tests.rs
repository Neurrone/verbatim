use verbatim_protocol::peer::FailureCode;
use verbatim_windows_calls::gone::{
    CO_E_OBJNOTCONNECTED, RPC_E_DISCONNECTED, RPC_E_SERVER_DIED, RPC_E_SERVER_DIED_DNE,
    RPC_S_CALL_FAILED, RPC_S_CALL_FAILED_DNE, RPC_S_SERVER_UNAVAILABLE, UIA_E_ELEMENTNOTAVAILABLE,
};
use verbatim_windows_calls::gone::{msaa_gone, uia_gone};
use verbatim_windows_calls::raw::{F64Bits, Raw, RawAnswer};
use verbatim_windows_calls::utf16::Utf16;

use super::*;
use crate::platform::GoneBy;

/// `E_ABORT`, which an application may answer of its own accord.
const E_ABORT: i32 = 0x8000_4004_u32.cast_signed();

/// A subject gone, told by a call that failed with `code`.
fn gone(code: i32) -> CallError {
    CallError::Gone(GoneBy::Answer(
        FailureCode::try_from(code).expect("a failure code"),
    ))
}

fn variant(vt: u16, v: Raw) -> Raw {
    Raw::Variant(Box::new(RawAnswer { vt, v }))
}

#[test]
fn each_type_a_reader_reads_parses_to_its_value() {
    let cases = [
        (variant(0, Raw::Null), Value::Absent),
        (variant(13, Raw::NotSupported), Value::Absent),
        (variant(13, Raw::Null), Value::Absent),
        (variant(13, Raw::Mixed), Value::Mixed),
        (variant(11, Raw::Bool(true)), Value::Bool(true)),
        (variant(3, Raw::Int(-7)), Value::I4(-7)),
        (variant(5, Raw::Float(F64Bits::of(1.5))), Value::R8(1.5)),
        (
            variant(8, Raw::Str(Utf16::from("Save"))),
            Value::Text("Save".to_owned()),
        ),
        (
            variant(0x2003, Raw::List(vec![Raw::Int(1), Raw::Int(2)])),
            Value::I4s(vec![1, 2]),
        ),
        (
            variant(0x2005, Raw::List(vec![Raw::Float(F64Bits::of(0.25))])),
            Value::R8s(vec![0.25]),
        ),
    ];
    for (raw, expected) in cases {
        assert_eq!(value(&raw), Ok(expected), "{raw:?}");
    }
}

#[test]
fn an_object_another_type_or_a_payload_its_type_does_not_hold_is_unreadable() {
    let unreadable = Err(CallError::Failed(AppFailure::Unreadable));
    let cases = [
        // An object other than the sentinels.
        variant(13, Raw::Unrecognized),
        // A type no reader reads, by its tag alone.
        variant(20, Raw::Null),
        // A string the live run could not read as one.
        variant(8, Raw::Null),
        // An integer past 32 bits under `VT_I4`.
        variant(3, Raw::Int(i64::from(i32::MAX) + 1)),
        // An array whose item is not of its type.
        variant(0x2003, Raw::List(vec![Raw::Int(1), Raw::Bool(false)])),
        // An answer that is no `VARIANT`.
        Raw::Int(1),
    ];
    for raw in cases {
        assert_eq!(value(&raw), unreadable, "{raw:?}");
    }
}

/// A text attribute that is an object, as a link's is, is one, whichever object
/// it is: a live read tells none but the sentinels.
#[test]
fn an_attribute_that_is_an_object_is_read_as_one() {
    let link = variant(13, Raw::Unrecognized);
    assert_eq!(attribute(&link), Attribute::Object);
    let unsupported = variant(13, Raw::NotSupported);
    assert_eq!(attribute(&unsupported), Attribute::Value(Value::Absent));
}

/// An `E_ABORT` a call answers is the application's own: the gate refuses
/// before a call, never by its answer.
#[test]
fn an_answered_e_abort_is_the_applications_failure() {
    assert_eq!(
        failure(Api::Uia, E_ABORT),
        CallError::Failed(AppFailure::of_code(E_ABORT))
    );
    assert_eq!(
        failure(Api::Msaa, RPC_E_DISCONNECTED),
        gone(RPC_E_DISCONNECTED)
    );
}

#[test]
fn the_server_being_unavailable_is_gone_for_ui_automation_and_a_failure_for_msaa() {
    assert_eq!(
        failure(Api::Uia, RPC_S_SERVER_UNAVAILABLE),
        gone(RPC_S_SERVER_UNAVAILABLE)
    );
    assert_eq!(
        failure(Api::Msaa, RPC_S_SERVER_UNAVAILABLE),
        CallError::Failed(AppFailure::of_code(RPC_S_SERVER_UNAVAILABLE))
    );
    for code in [
        UIA_E_ELEMENTNOTAVAILABLE,
        RPC_S_CALL_FAILED,
        RPC_S_CALL_FAILED_DNE,
    ] {
        assert!(uia_gone(code) && !msaa_gone(code), "{code:#x}");
    }
    for code in [
        RPC_E_DISCONNECTED,
        CO_E_OBJNOTCONNECTED,
        RPC_E_SERVER_DIED,
        RPC_E_SERVER_DIED_DNE,
    ] {
        assert!(uia_gone(code) && msaa_gone(code), "{code:#x}");
    }
}
