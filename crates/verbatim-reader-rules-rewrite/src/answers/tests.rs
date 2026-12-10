use std::cell::Cell;

use verbatim_model::peer::AppFailure;
use verbatim_recording::raw::{F64Bits, Raw, RawAnswer};
use verbatim_recording::utf16::Utf16;

use super::*;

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

#[test]
fn the_gates_e_abort_is_refused_only_when_its_one_reading_says_dead() {
    let reads = &Cell::new(0);
    let gate = |dead| {
        move || {
            reads.set(reads.get() + 1);
            dead
        }
    };
    assert_eq!(failure(Api::Uia, E_ABORT, gate(true)), CallError::Refused);
    assert_eq!(
        failure(Api::Uia, E_ABORT, gate(false)),
        CallError::Failed(AppFailure::of_code(E_ABORT))
    );
    assert_eq!(reads.get(), 2);
    // Any other code is decided without reading the gate.
    assert_eq!(
        failure(Api::Msaa, RPC_E_DISCONNECTED, gate(true)),
        CallError::Gone
    );
    assert_eq!(reads.get(), 2);
}

#[test]
fn the_server_being_unavailable_is_gone_for_ui_automation_and_a_failure_for_msaa() {
    let never = || panic!("the gate is read only for E_ABORT");
    assert_eq!(
        failure(Api::Uia, RPC_S_SERVER_UNAVAILABLE, never),
        CallError::Gone
    );
    assert_eq!(
        failure(Api::Msaa, RPC_S_SERVER_UNAVAILABLE, never),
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
