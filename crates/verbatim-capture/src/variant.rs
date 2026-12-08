//! Variants, arrays and runtime ids as the recording has them: what the call
//! gave, with nothing taken to mean something else.

use std::mem::ManuallyDrop;

use verbatim_world::format::{Double, ElementId, Value};
use windows::Win32::System::Com::{CoTaskMemFree, SAFEARRAY};
use windows::Win32::System::Ole::{SafeArrayGetElement, SafeArrayGetLBound, SafeArrayGetUBound};
use windows::Win32::System::Variant::{
    VARENUM, VARIANT, VARIANT_0, VARIANT_0_0, VARIANT_0_0_0, VT_ARRAY, VT_BOOL, VT_BSTR, VT_EMPTY,
    VT_I4, VT_R8, VT_UNKNOWN, VT_VARIANT, VariantToDoubleArrayAlloc, VariantToInt32ArrayAlloc,
};
use windows::Win32::UI::Accessibility::{
    IUIAutomationElement, IUIAutomationElementArray, UiaGetReservedMixedAttributeValue,
    UiaGetReservedNotSupportedValue,
};
use windows::core::{BSTR, IUnknown, Interface};

/// A variant's value. The elements it names join `names`.
pub fn value(variant: &VARIANT, names: &mut Vec<(ElementId, IUIAutomationElement)>) -> Value {
    let read = match variant.vt() {
        VT_EMPTY => Some(Value::Empty),
        VT_BOOL => bool::try_from(variant).ok().map(Value::Bool),
        VT_I4 => i32::try_from(variant).ok().map(Value::I4),
        VT_R8 => {
            let number = f64::try_from(variant).ok();
            number.map(|number| Value::R8(Double(number)))
        }
        // A null string in a variant of this type is the empty one.
        VT_BSTR => {
            let text = BSTR::try_from(variant).ok();
            text.map(|text| Value::Text(String::from_utf16_lossy(&text)))
        }
        VT_UNKNOWN => {
            // SAFETY: a variant's tagged member, which every variant has.
            let tagged = unsafe { &variant.Anonymous.Anonymous };
            // SAFETY: a variant of this type holds its object in this member.
            let object = unsafe { &tagged.Anonymous.punkVal };
            match &**object {
                Some(object) => unknown(object, names),
                // A null object in a variant of this type is the empty one.
                None => Some(Value::Empty),
            }
        }
        VARENUM(vt) if vt == VT_ARRAY.0 | VT_I4.0 => integers(variant).map(Value::I4s),
        VARENUM(vt) if vt == VT_ARRAY.0 | VT_R8.0 => {
            let numbers = doubles(variant);
            numbers.map(|numbers| Value::R8s(numbers.into_iter().map(Double).collect()))
        }
        _ => None,
    };
    read.unwrap_or(Value::Other(variant.vt().0))
}

/// What an object a variant holds is: a reserved value, an element or an
/// array of them.
fn unknown(object: &IUnknown, names: &mut Vec<(ElementId, IUIAutomationElement)>) -> Option<Value> {
    // SAFETY: a local call that answers the process's one such object.
    if unsafe { UiaGetReservedNotSupportedValue() }.is_ok_and(|reserved| reserved == *object) {
        return Some(Value::NotSupported);
    }
    // SAFETY: as above.
    if unsafe { UiaGetReservedMixedAttributeValue() }.is_ok_and(|reserved| reserved == *object) {
        return Some(Value::Mixed);
    }
    let mut name = |element: IUIAutomationElement| {
        let id = named(&runtime_id(&element)?);
        names.push((id.clone(), element));
        Some(id)
    };
    if let Ok(element) = object.cast::<IUIAutomationElement>() {
        return name(element).map(Value::Element);
    }
    let array: IUIAutomationElementArray = object.cast().ok()?;
    // SAFETY: a local read of a live array.
    let length = unsafe { array.Length() }.ok()?;
    let elements = (0..length).map(|index| {
        // SAFETY: as above, with an index inside it.
        name(unsafe { array.GetElement(index) }.ok()?)
    });
    elements.collect::<Option<_>>().map(Value::Elements)
}

/// An element's name in a captured world.
#[must_use]
pub fn named(runtime_id: &[i32]) -> ElementId {
    let numbers: Vec<String> = runtime_id.iter().map(i32::to_string).collect();
    ElementId(numbers.join("."))
}

/// An element's runtime id, none for one that has none. Local.
#[must_use]
pub fn runtime_id(element: &IUIAutomationElement) -> Option<Vec<i32>> {
    // SAFETY: a local read of a live element; the array is this function's.
    let array = unsafe { element.GetRuntimeId() }.ok()?;
    integers(&holding(VT_I4, array)).filter(|id| !id.is_empty())
}

/// A variant that owns `array`, whose items are of type `item`.
pub(crate) fn holding(item: VARENUM, array: *mut SAFEARRAY) -> VARIANT {
    VARIANT {
        Anonymous: VARIANT_0 {
            Anonymous: ManuallyDrop::new(VARIANT_0_0 {
                vt: VARENUM(VT_ARRAY.0 | item.0),
                wReserved1: 0,
                wReserved2: 0,
                wReserved3: 0,
                Anonymous: VARIANT_0_0_0 { parray: array },
            }),
        },
    }
}

/// The variants in an array of them, which it frees.
pub(crate) fn variants(array: *mut SAFEARRAY) -> Option<Vec<VARIANT>> {
    let owner = holding(VT_VARIANT, array);
    // SAFETY: a live array of one dimension, only read.
    let first = unsafe { SafeArrayGetLBound(array, 1) }.ok()?;
    // SAFETY: as above.
    let last = unsafe { SafeArrayGetUBound(array, 1) }.ok()?;
    let items = (first..=last).map(|index| {
        let mut item = VARIANT::default();
        // SAFETY: an array of variants, which copies one into `item`.
        let read = unsafe { SafeArrayGetElement(array, &raw const index, (&raw mut item).cast()) };
        read.ok().map(|()| item)
    });
    let items = items.collect();
    drop(owner);
    items
}

fn integers(variant: &VARIANT) -> Option<Vec<i32>> {
    let (mut items, mut count) = (std::ptr::null_mut(), 0);
    // SAFETY: a live variant and two local out-parameters.
    unsafe { VariantToInt32ArrayAlloc(variant, &raw mut items, &raw mut count) }.ok()?;
    // SAFETY: what the call just allocated.
    Some(unsafe { taken(items, count) })
}

fn doubles(variant: &VARIANT) -> Option<Vec<f64>> {
    let (mut items, mut count) = (std::ptr::null_mut(), 0);
    // SAFETY: as above.
    unsafe { VariantToDoubleArrayAlloc(variant, &raw mut items, &raw mut count) }.ok()?;
    // SAFETY: as above.
    Some(unsafe { taken(items, count) })
}

/// Copies and frees `count` items.
///
/// # Safety
///
/// `items` must be null, or hold that many from COM's allocator, which the
/// caller gives up.
unsafe fn taken<T: Copy>(items: *mut T, count: u32) -> Vec<T> {
    if items.is_null() {
        return Vec::new();
    }
    // SAFETY: as the caller promises.
    let copied = unsafe { std::slice::from_raw_parts(items, crate::widths::count(count)) }.to_vec();
    // SAFETY: as above, freed once.
    unsafe { CoTaskMemFree(Some(items.cast())) };
    copied
}

#[cfg(test)]
mod tests {
    use windows::Win32::System::Variant::{InitVariantFromDoubleArray, InitVariantFromInt32Array};

    use super::*;

    /// A variant of the object type that holds no object.
    fn null_object() -> VARIANT {
        VARIANT {
            Anonymous: VARIANT_0 {
                Anonymous: ManuallyDrop::new(VARIANT_0_0 {
                    vt: VT_UNKNOWN,
                    wReserved1: 0,
                    wReserved2: 0,
                    wReserved3: 0,
                    Anonymous: VARIANT_0_0_0 {
                        punkVal: ManuallyDrop::new(None),
                    },
                }),
            },
        }
    }

    #[test]
    fn each_variant_keeps_its_own_kind() {
        // SAFETY: a local call that copies the items.
        let integers = unsafe { InitVariantFromInt32Array(&[42, -7]) }.expect("an array");
        // SAFETY: as above.
        let doubles = unsafe { InitVariantFromDoubleArray(&[0.5]) }.expect("an array");
        // SAFETY: a local call.
        let unsupported = unsafe { UiaGetReservedNotSupportedValue() }.expect("an object");
        let mut names = Vec::new();
        let cases = [
            (VARIANT::default(), Value::Empty),
            (VARIANT::from(false), Value::Bool(false)),
            (VARIANT::from(3), Value::I4(3)),
            (VARIANT::from(0.25), Value::R8(Double(0.25))),
            (
                VARIANT::from("a\u{1F600}"),
                Value::Text("a\u{1F600}".to_owned()),
            ),
            (VARIANT::from(""), Value::Text(String::new())),
            (integers, Value::I4s(vec![42, -7])),
            (doubles, Value::R8s(vec![Double(0.5)])),
            (VARIANT::from(unsupported), Value::NotSupported),
            (null_object(), Value::Empty),
            // A type no reader has met is named rather than guessed at.
            (VARIANT::from(7_i64), Value::Other(20)),
        ];
        for (variant, expected) in cases {
            assert_eq!(value(&variant, &mut names), expected);
        }
        assert_eq!(names, []);
    }

    #[test]
    fn a_value_that_is_not_a_number_is_read_back_as_it_was_written() {
        // SAFETY: a local call that copies the items.
        let array = unsafe { InitVariantFromDoubleArray(&[f64::NAN, 0.5]) }.expect("an array");
        let each = [f64::NAN, f64::INFINITY, f64::NEG_INFINITY].map(VARIANT::from);
        for variant in each.into_iter().chain([array]) {
            let value = value(&variant, &mut Vec::new());
            let written = serde_json::to_string(&value).expect("a value is JSON");
            let read = serde_json::from_str(&written);
            assert_eq!(
                read.map_err(|error| format!("{written}: {error}")),
                Ok(value)
            );
        }
    }
}
