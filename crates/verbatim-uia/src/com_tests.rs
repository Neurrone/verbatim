use windows::Win32::Foundation::{
    CO_E_OBJNOTCONNECTED, E_ABORT, E_FAIL, RPC_E_DISCONNECTED, RPC_E_SERVER_DIED,
    RPC_E_SERVER_DIED_DNE,
};
use windows::Win32::System::Variant::{
    InitVariantFromDoubleArray, InitVariantFromInt32Array, VARIANT,
};
use windows::Win32::UI::Accessibility::{
    UIA_E_ELEMENTNOTAVAILABLE, UIA_E_TIMEOUT, UiaGetReservedMixedAttributeValue,
    UiaGetReservedNotSupportedValue,
};
use windows::core::{BSTR, HRESULT, IUnknown, Interface};

use super::*;
use verbatim_windows_calls::failure::{AppFailure, FailureCode, GoneBy};

/// The RPC server is unavailable, as an `HRESULT`: what a call answers once
/// the provider's process has exited.
const RPC_S_SERVER_UNAVAILABLE: HRESULT = HRESULT(0x8007_06BA_u32.cast_signed());

/// The remote procedure call failed, as an `HRESULT`.
const RPC_S_CALL_FAILED: HRESULT = HRESULT(0x8007_06BE_u32.cast_signed());

/// The remote procedure call failed and did not execute, as an `HRESULT`.
const RPC_S_CALL_FAILED_DNE: HRESULT = HRESULT(0x8007_06BF_u32.cast_signed());

fn not_supported() -> VARIANT {
    // SAFETY: a local call that returns UIA's process-wide sentinel.
    VARIANT::from(unsafe { UiaGetReservedNotSupportedValue() }.expect("UIA's sentinel"))
}

fn mixed() -> VARIANT {
    // SAFETY: as above.
    VARIANT::from(unsafe { UiaGetReservedMixedAttributeValue() }.expect("UIA's sentinel"))
}

fn text(text: &str) -> VARIANT {
    VARIANT::from(BSTR::from(text))
}

fn integers(values: &[i32]) -> VARIANT {
    // SAFETY: the call copies the slice into a new array the variant owns.
    unsafe { InitVariantFromInt32Array(values) }.expect("an array")
}

fn doubles(values: &[f64]) -> VARIANT {
    // SAFETY: as above.
    unsafe { InitVariantFromDoubleArray(values) }.expect("an array")
}

fn failure(code: HRESULT) -> windows::core::Error {
    windows::core::Error::from(code)
}

#[test]
fn a_variant_is_parsed_as_what_it_holds() {
    assert_eq!(Variant::of(&VARIANT::default()), Variant::Empty);
    assert_eq!(Variant::of(&VARIANT::from(true)), Variant::Bool(true));
    assert_eq!(Variant::of(&VARIANT::from(false)), Variant::Bool(false));
    assert_eq!(Variant::of(&VARIANT::from(-3i32)), Variant::I4(-3));
    assert_eq!(Variant::of(&VARIANT::from(1.5f64)), Variant::R8(1.5));
    assert_eq!(Variant::of(&text("a b")), Variant::Text("a b".to_owned()));
    assert_eq!(Variant::of(&text("")), Variant::Text(String::new()));
    assert_eq!(Variant::of(&integers(&[1, 2])), Variant::I4s(vec![1, 2]));
    assert_eq!(Variant::of(&integers(&[])), Variant::I4s(Vec::new()));
    assert_eq!(
        Variant::of(&doubles(&[0.5, 2.0])),
        Variant::R8s(vec![0.5, 2.0])
    );
    assert_eq!(Variant::of(&not_supported()), Variant::NotSupported);
    assert_eq!(Variant::of(&mixed()), Variant::Mixed);
    // A 16-bit integer is no type UI Automation answers with.
    assert_eq!(Variant::of(&VARIANT::from(4i16)), Variant::Other(2));
}

#[test]
fn an_object_that_is_no_sentinel_is_parsed_as_itself() {
    let uia = crate::Uia::new().expect("a client");
    let object: IUnknown = uia.client().cast().expect("an object");
    assert_eq!(
        Variant::of(&VARIANT::from(object.clone())),
        Variant::Unknown(object)
    );
}

#[test]
fn text_is_read_from_text_and_numbers_and_is_none_when_empty() {
    assert_eq!(variant_string(&text("a")).as_deref(), Some("a"));
    assert_eq!(variant_string(&VARIANT::from(42i32)).as_deref(), Some("42"));
    assert_eq!(variant_string(&text("")), None);
    assert_eq!(variant_string(&VARIANT::default()), None);
}

#[test]
fn each_scalar_reader_answers_only_its_own_type() {
    assert_eq!(variant_i32(&VARIANT::from(7i32)), Some(7));
    assert_eq!(variant_i32(&text("x")), None);
    assert_eq!(variant_optional_bool(&VARIANT::from(true)), Some(true));
    assert_eq!(variant_optional_bool(&VARIANT::from(1i32)), None);
    assert_eq!(variant_optional_bool(&not_supported()), None);
    assert_eq!(variant_f64(&VARIANT::from(0.25f64)), Some(0.25));
    assert_eq!(variant_f64(&VARIANT::from(1i32)), None);
    assert!(variant_bool(&VARIANT::from(true)));
    assert!(!variant_bool(&VARIANT::from(false)));
    // Absent or unsupported reads as not set.
    assert!(!variant_bool(&VARIANT::default()));
    assert!(!variant_bool(&not_supported()));
}

#[test]
fn integers_are_read_from_an_array_or_a_single_one() {
    assert_eq!(variant_i32_array(&integers(&[3, 4])), Some(vec![3, 4]));
    assert_eq!(variant_i32_array(&VARIANT::from(3i32)), Some(vec![3]));
    assert_eq!(variant_i32_array(&doubles(&[3.0])), None);
    assert_eq!(variant_i32_array(&not_supported()), None);
    assert_eq!(variant_i32_array(&mixed()), None);
}

#[test]
fn each_sentinel_is_told_from_the_other_and_from_values() {
    assert!(is_not_supported(&not_supported()));
    assert!(!is_not_supported(&mixed()));
    assert!(!is_not_supported(&VARIANT::default()));
    assert!(is_mixed(&mixed()));
    assert!(!is_mixed(&not_supported()));
    assert!(!is_mixed(&VARIANT::from(1i32)));
}

#[test]
fn a_variant_with_no_element_has_none() {
    assert!(variant_element(&VARIANT::default()).is_none());
    assert!(variant_element(&not_supported()).is_none());
    assert!(variant_element(&VARIANT::from(1i32)).is_none());
    assert_eq!(variant_element_count(&VARIANT::default()), 0);
    assert_eq!(variant_element_count(&not_supported()), 0);
}

#[test]
fn a_gone_element_is_told_by_its_failure_and_a_timeout_is_not_gone() {
    let gone = [
        HRESULT(UIA_E_ELEMENTNOTAVAILABLE.cast_signed()),
        RPC_E_DISCONNECTED,
        CO_E_OBJNOTCONNECTED,
        RPC_E_SERVER_DIED,
        RPC_E_SERVER_DIED_DNE,
        RPC_S_SERVER_UNAVAILABLE,
        RPC_S_CALL_FAILED,
        RPC_S_CALL_FAILED_DNE,
    ];
    for code in gone {
        let told = Err(CallError::Gone(GoneBy::Answer(
            FailureCode::try_from(code.0).expect("a failure code"),
        )));
        assert_eq!(called(code), told, "{code:?}");
    }
    let timeout = HRESULT(UIA_E_TIMEOUT.cast_signed());
    assert_eq!(
        called(timeout),
        Err(CallError::Failed(AppFailure::TimedOut))
    );
    assert_eq!(
        called(E_FAIL),
        Err(CallError::Failed(AppFailure::of_code(E_FAIL.0)))
    );
}

/// A call that failed with `code`, as a wrapper answers it.
fn called(code: HRESULT) -> Call<()> {
    Err::<(), _>(failure(code)).called()
}

/// A null object, which `windows` reports as an error with no failure
/// code, is nothing found where a call may find nothing, and a failure
/// that gave no code anywhere else.
#[test]
fn a_null_object_is_nothing_found_or_a_failure_with_no_code() {
    let null = || Err::<(), _>(windows::core::Error::empty());
    assert_eq!(null().found(), Ok(None));
    assert_eq!(
        null().called(),
        Err(CallError::Failed(AppFailure::Unreadable))
    );
    assert_eq!(Ok(()).found(), Ok(Some(())));
    let failed = Err(CallError::Failed(AppFailure::of_code(E_FAIL.0)));
    assert_eq!(Err::<(), _>(failure(E_FAIL)).found(), failed);
}

/// A charge whose worker is abandoned.
struct Dead;

impl verbatim_win32::calls::Charge for Dead {
    fn is_dead(&self) -> bool {
        true
    }
}

/// A call an application answers with `E_ABORT` failed, with that code; one
/// the gate refused was not made, and no code says so.
#[test]
fn an_applications_abort_and_the_gates_refusal_are_apart() {
    use crate::ElementExt as _;
    let aborted = Err(CallError::Failed(AppFailure::of_code(E_ABORT.0)));
    assert_eq!(called(E_ABORT), aborted);
    std::thread::spawn(|| {
        let uia = crate::Uia::new().expect("a client");
        let root = uia.root_element().expect("the desktop's root");
        verbatim_win32::calls::install(std::sync::Arc::new(Dead));
        let refused = root.has_keyboard_focus();
        verbatim_win32::calls::uninstall();
        assert_eq!(refused, Err(CallError::Refused));
        assert!(root.has_keyboard_focus().is_ok());
    })
    .join()
    .expect("the gated thread");
}

/// The array a variant holds, which stays the variant's.
fn array_of(value: &VARIANT) -> *mut SAFEARRAY {
    // SAFETY: every initialized variant holds its type tag and value in
    // this member of the outer union.
    let tagged = unsafe { &value.Anonymous.Anonymous };
    // SAFETY: the variant was made from an array, so the union holds its
    // SAFEARRAY pointer.
    unsafe { tagged.Anonymous.parray }
}

#[test]
fn an_array_of_the_wrong_shape_is_malformed_never_empty() {
    let reals = doubles(&[3.0, 4.0]);
    // SAFETY: the variant's live array, only read.
    let read = unsafe { read_safearray::<f64>(array_of(&reals)) };
    assert_eq!(read, Ok(vec![3.0, 4.0]));
    // SAFETY: as above.
    let read = unsafe { read_safearray::<i32>(array_of(&reals)) };
    assert_eq!(read, Err(Malformed("an array of elements of another size")));
    let bounds = [windows::Win32::System::Com::SAFEARRAYBOUND {
        cElements: 1,
        lLbound: 0,
    }; 2];
    // SAFETY: a local call that makes an array this test owns.
    let square = unsafe { windows::Win32::System::Ole::SafeArrayCreate(VT_I4, 2, bounds.as_ptr()) };
    assert!(!square.is_null());
    // SAFETY: the array just made, owned here and destroyed by the call.
    let read = unsafe { take_i32_safearray(square) };
    assert_eq!(read, Err(Malformed("an array of more than one dimension")));
    // SAFETY: a null array is allowed.
    let read = unsafe { read_safearray::<i32>(std::ptr::null_mut()) };
    assert_eq!(read, Ok(Vec::new()));
}

/// Each `VARIANT` is written raw with its type tag, the two sentinels and
/// another object named apart, and the shared parse reads back what
/// `Variant::of` reads (`docs/design/recording.md`, section 3.1).
#[test]
fn a_variant_is_written_raw_and_parsed_back_by_the_shared_parse() {
    use verbatim_reader_rules_rewrite::answers;
    use verbatim_reader_rules_rewrite::platform::Value;
    use verbatim_recording::raw::RawAnswer;
    let raw = |vt: u16, v: Raw| Raw::Variant(Box::new(RawAnswer { vt, v }));
    assert_eq!(raw_variant(&not_supported()), raw(13, Raw::NotSupported));
    assert_eq!(raw_variant(&mixed()), raw(13, Raw::Mixed));
    let uia = crate::Uia::new().expect("a client");
    let object: IUnknown = uia.client().cast().expect("an object");
    assert_eq!(
        raw_variant(&VARIANT::from(object.clone())),
        raw(13, Raw::Unrecognized)
    );
    assert_eq!(raw_variant(&VARIANT::default()), raw(0, Raw::Null));
    let cases = [
        (not_supported(), Ok(Value::Absent)),
        (mixed(), Ok(Value::Mixed)),
        (text("Save"), Ok(Value::Text("Save".to_owned()))),
        (integers(&[42, 7]), Ok(Value::I4s(vec![42, 7]))),
        (doubles(&[1.5]), Ok(Value::R8s(vec![1.5]))),
        (
            VARIANT::from(7u32),
            Err(verbatim_protocol::peer::AppFailure::Unreadable),
        ),
        (
            VARIANT::from(object),
            Err(verbatim_protocol::peer::AppFailure::Unreadable),
        ),
    ];
    for (variant, expected) in cases {
        assert_eq!(
            answers::new_value(&raw_variant(&variant)),
            expected,
            "{variant:?}"
        );
    }
}
