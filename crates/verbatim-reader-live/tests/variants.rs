//! What UI Automation's wrapper writes of a `VARIANT` is read back by the
//! readers' parse.

#![allow(clippy::expect_used)]
#![expect(
    unsafe_code,
    reason = "the test makes each `VARIANT` by Windows' own calls"
)]

use verbatim_protocol::peer::AppFailure;
use verbatim_reader_rules::answers;
use verbatim_reader_rules::platform::Value;
use verbatim_recording::raw::{Raw, RawAnswer};
use verbatim_uia::{Uia, raw_variant};
use windows::Win32::System::Variant::{
    InitVariantFromDoubleArray, InitVariantFromInt32Array, VARIANT,
};
use windows::Win32::UI::Accessibility::{
    UiaGetReservedMixedAttributeValue, UiaGetReservedNotSupportedValue,
};
use windows::core::{BSTR, IUnknown, Interface};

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

/// Each `VARIANT` is written raw with its type tag, the two sentinels and
/// another object named apart, and the shared parse reads back what
/// `Variant::of` reads.
#[test]
fn a_variant_is_written_raw_and_parsed_back_by_the_shared_parse() {
    let raw = |vt: u16, v: Raw| Raw::Variant(Box::new(RawAnswer { vt, v }));
    assert_eq!(raw_variant(&not_supported()), raw(13, Raw::NotSupported));
    assert_eq!(raw_variant(&mixed()), raw(13, Raw::Mixed));
    let uia = Uia::new().expect("a client");
    let object: IUnknown = uia.client().cast().expect("an object");
    assert_eq!(
        raw_variant(&VARIANT::from(object.clone())),
        raw(13, Raw::Unrecognized)
    );
    assert_eq!(raw_variant(&VARIANT::default()), raw(0, Raw::Null));
    let cases = [
        (VARIANT::default(), Ok(Value::Absent)),
        (VARIANT::from(true), Ok(Value::Bool(true))),
        (VARIANT::from(-4i32), Ok(Value::I4(-4))),
        (VARIANT::from(0.5f64), Ok(Value::R8(0.5))),
        (text(""), Ok(Value::Text(String::new()))),
        (not_supported(), Ok(Value::Absent)),
        (mixed(), Ok(Value::Mixed)),
        (text("Save"), Ok(Value::Text("Save".to_owned()))),
        (integers(&[42, 7]), Ok(Value::I4s(vec![42, 7]))),
        (doubles(&[1.5]), Ok(Value::R8s(vec![1.5]))),
        (VARIANT::from(7u32), Err(AppFailure::Unreadable)),
        (VARIANT::from(object), Err(AppFailure::Unreadable)),
    ];
    for (variant, expected) in cases {
        assert_eq!(
            answers::new_value(&raw_variant(&variant)),
            expected,
            "{variant:?}"
        );
    }
}
