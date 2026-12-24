//! One test of each instruction's exact bytes. The expected bytes are
//! written out from the layout, not produced by the encoder.
//!
//! The layouts are those of NVDA's
//! `source/UIAHandler/_remoteOps/instructions/` and `builder.py` (copyright
//! NV Access Limited and contributors, GPL version 2 or later, used here
//! under GPL-3.0-or-later) and, where [`instruction`](super) says so, of
//! Microsoft's `RemoteOperationInstructions.h` and
//! `RemoteOperationInstructionSerialization.cpp` from
//! `microsoft-ui-uiautomation`, which carry this notice:
//!
//! Copyright (c) Microsoft Corporation. Licensed under the MIT License.

use std::collections::BTreeSet;

use windows::core::GUID;

use super::{Instruction as I, OperandId, TypeTest};
use crate::opcode::{Comparison, Opcode, PointProperty, RectProperty};

fn id(value: u32) -> OperandId {
    OperandId(value)
}

/// Little-endian 32-bit words, the shape of nearly every instruction.
fn words(words: &[i64]) -> Vec<u8> {
    words
        .iter()
        .flat_map(|&word| {
            u32::try_from(word & 0xFFFF_FFFF)
                .expect("a 32-bit word")
                .to_le_bytes()
        })
        .collect()
}

fn encoded(instruction: &I) -> Vec<u8> {
    let mut out = Vec::new();
    instruction.encode(&mut out);
    out
}

/// Every instruction with operands 1, 2, 3... and its expected bytes.
#[allow(clippy::too_many_lines)] // One entry per instruction.
fn table() -> Vec<(I, Vec<u8>)> {
    let mut table = vec![
        (I::Nop, words(&[0x00])),
        (
            I::Set {
                target: id(1),
                value: id(2),
            },
            words(&[0x01, 1, 2]),
        ),
        (
            I::ForkIfTrue {
                condition: id(1),
                offset: -3,
            },
            words(&[0x02, 1, -3]),
        ),
        (
            I::ForkIfFalse {
                condition: id(1),
                offset: 4,
            },
            words(&[0x03, 1, 4]),
        ),
        (I::Fork { offset: -5 }, words(&[0x04, -5])),
        (I::Halt, words(&[0x05])),
        (
            I::NewLoopBlock {
                break_offset: 7,
                continue_offset: 1,
            },
            words(&[0x06, 7, 1]),
        ),
        (I::EndLoopBlock, words(&[0x07])),
        (I::BreakLoop, words(&[0x08])),
        (I::ContinueLoop, words(&[0x09])),
        (I::NewTryBlock { catch_offset: 6 }, words(&[0x0A, 6])),
        (I::EndTryBlock, words(&[0x0B])),
        (I::SetOperationStatus { status: id(1) }, words(&[0x0C, 1])),
        (I::GetOperationStatus { result: id(1) }, words(&[0x0D, 1])),
        (
            I::Add {
                target: id(1),
                value: id(2),
            },
            words(&[0x0E, 1, 2]),
        ),
        (
            I::Subtract {
                target: id(1),
                value: id(2),
            },
            words(&[0x0F, 1, 2]),
        ),
        (
            I::Multiply {
                target: id(1),
                value: id(2),
            },
            words(&[0x10, 1, 2]),
        ),
        (
            I::Divide {
                target: id(1),
                value: id(2),
            },
            words(&[0x11, 1, 2]),
        ),
        (
            I::BinaryAdd {
                result: id(1),
                left: id(2),
                right: id(3),
            },
            words(&[0x12, 1, 2, 3]),
        ),
        (
            I::BinarySubtract {
                result: id(1),
                left: id(2),
                right: id(3),
            },
            words(&[0x13, 1, 2, 3]),
        ),
        (
            I::BinaryMultiply {
                result: id(1),
                left: id(2),
                right: id(3),
            },
            words(&[0x14, 1, 2, 3]),
        ),
        (
            I::BinaryDivide {
                result: id(1),
                left: id(2),
                right: id(3),
            },
            words(&[0x15, 1, 2, 3]),
        ),
        (I::InPlaceBoolNot { target: id(1) }, words(&[0x16, 1])),
        (
            I::InPlaceBoolAnd {
                target: id(1),
                value: id(2),
            },
            words(&[0x17, 1, 2]),
        ),
        (
            I::InPlaceBoolOr {
                target: id(1),
                value: id(2),
            },
            words(&[0x18, 1, 2]),
        ),
        (
            I::BoolNot {
                result: id(1),
                target: id(2),
            },
            words(&[0x19, 1, 2]),
        ),
        (
            I::BoolAnd {
                result: id(1),
                left: id(2),
                right: id(3),
            },
            words(&[0x1A, 1, 2, 3]),
        ),
        (
            I::BoolOr {
                result: id(1),
                left: id(2),
                right: id(3),
            },
            words(&[0x1B, 1, 2, 3]),
        ),
        (
            I::Compare {
                result: id(1),
                left: id(2),
                right: id(3),
                comparison: Comparison::LessThan,
            },
            words(&[0x1C, 1, 2, 3, 3]),
        ),
        (
            I::NewInt {
                result: id(1),
                value: -2,
            },
            words(&[0x1D, 1, -2]),
        ),
        (
            I::NewUint {
                result: id(1),
                value: 0xFFFF_FFFE,
            },
            words(&[0x1E, 1, 0xFFFF_FFFE]),
        ),
        (I::NewArray { result: id(1) }, words(&[0x25, 1])),
        (I::NewStringMap { result: id(1) }, words(&[0x26, 1])),
        (I::NewNull { result: id(1) }, words(&[0x27, 1])),
        (
            I::GetPointProperty {
                result: id(1),
                target: id(2),
                property: PointProperty::Y,
            },
            words(&[0x28, 1, 2, 1]),
        ),
        (
            I::GetRectProperty {
                result: id(1),
                target: id(2),
                property: RectProperty::Width,
            },
            words(&[0x29, 1, 2, 1]),
        ),
        (
            I::ArrayAppend {
                target: id(1),
                value: id(2),
            },
            words(&[0x2A, 1, 2]),
        ),
        (
            I::ArraySetAt {
                target: id(1),
                index: id(2),
                value: id(3),
            },
            words(&[0x2B, 1, 2, 3]),
        ),
        (
            I::ArrayRemoveAt {
                result: id(1),
                target: id(2),
                index: id(3),
            },
            words(&[0x2C, 1, 2, 3]),
        ),
        (
            I::ArrayGetAt {
                result: id(1),
                target: id(2),
                index: id(3),
            },
            words(&[0x2D, 1, 2, 3]),
        ),
        (
            I::ArraySize {
                result: id(1),
                target: id(2),
            },
            words(&[0x2E, 1, 2]),
        ),
        (
            I::StringMapInsert {
                target: id(1),
                key: id(2),
                value: id(3),
            },
            words(&[0x2F, 1, 2, 3]),
        ),
        (
            I::StringMapRemove {
                result: id(1),
                target: id(2),
                key: id(3),
            },
            words(&[0x30, 1, 2, 3]),
        ),
        (
            I::StringMapHasKey {
                result: id(1),
                target: id(2),
                key: id(3),
            },
            words(&[0x31, 1, 2, 3]),
        ),
        (
            I::StringMapLookup {
                result: id(1),
                target: id(2),
                key: id(3),
            },
            words(&[0x32, 1, 2, 3]),
        ),
        (
            I::StringMapSize {
                result: id(1),
                target: id(2),
            },
            words(&[0x33, 1, 2]),
        ),
        (
            I::StringGetAt {
                result: id(1),
                target: id(2),
                index: id(3),
            },
            words(&[0x34, 1, 2, 3]),
        ),
        (
            I::StringSubstr {
                result: id(1),
                target: id(2),
                index: id(3),
                length: id(4),
            },
            words(&[0x35, 1, 2, 3, 4]),
        ),
        (
            I::StringConcat {
                result: id(1),
                left: id(2),
                right: id(3),
            },
            words(&[0x36, 1, 2, 3]),
        ),
        (
            I::StringSize {
                result: id(1),
                target: id(2),
            },
            words(&[0x37, 1, 2]),
        ),
        (
            I::GetPropertyValue {
                result: id(1),
                target: id(2),
                property: id(3),
                ignore_default: id(4),
            },
            words(&[0x38, 1, 2, 3, 4]),
        ),
        (
            I::Navigate {
                result: id(1),
                target: id(2),
                direction: id(3),
            },
            words(&[0x39, 1, 2, 3]),
        ),
        (
            I::LookupId {
                result: id(1),
                guid: id(2),
                identifier_type: 3,
            },
            words(&[0x4A, 1, 2, 3]),
        ),
        (
            I::LookupGuid {
                result: id(1),
                id: id(2),
                identifier_type: 0,
            },
            words(&[0x4B, 1, 2, 0]),
        ),
        (I::NewCacheRequest { result: id(1) }, words(&[0x4C, 1])),
        (
            I::CacheRequestAddProperty {
                target: id(1),
                property: id(2),
            },
            words(&[0x4E, 1, 2]),
        ),
        (
            I::CacheRequestAddPattern {
                target: id(1),
                pattern: id(2),
            },
            words(&[0x4F, 1, 2]),
        ),
        (
            I::PopulateCache {
                target: id(1),
                cache_request: id(2),
            },
            words(&[0x50, 1, 2]),
        ),
        (
            I::Stringify {
                result: id(1),
                target: id(2),
            },
            words(&[0x51, 1, 2]),
        ),
        (
            I::GetMetadataValue {
                result: id(1),
                target: id(2),
                property: id(3),
                metadata: id(4),
            },
            words(&[0x52, 1, 2, 3, 4]),
        ),
        (
            I::CallExtension {
                target: id(1),
                extension: id(2),
                arguments: vec![id(3), id(4)],
            },
            words(&[0x53, 1, 2, 2, 3, 4]),
        ),
        (
            I::IsExtensionSupported {
                result: id(1),
                target: id(2),
                extension: id(3),
            },
            words(&[0x54, 1, 2, 3]),
        ),
        (
            I::TextRangeClone {
                result: id(1),
                target: id(2),
            },
            words(&[0x271E_0103, 1, 2]),
        ),
        (
            I::TextRangeCompare {
                result: id(1),
                target: id(2),
                other: id(3),
            },
            words(&[0x271E_0104, 1, 2, 3]),
        ),
        (
            I::TextRangeCompareEndpoints {
                result: id(1),
                target: id(2),
                endpoint: id(3),
                other: id(4),
                other_endpoint: id(5),
            },
            words(&[0x271E_0105, 1, 2, 3, 4, 5]),
        ),
        (
            I::TextRangeExpandToEnclosingUnit {
                target: id(1),
                unit: id(2),
            },
            words(&[0x271E_0106, 1, 2]),
        ),
        (
            I::TextRangeFindAttribute {
                result: id(1),
                target: id(2),
                attribute: id(3),
                value: id(4),
                backward: id(5),
            },
            words(&[0x271E_0107, 1, 2, 3, 4, 5]),
        ),
        (
            I::TextRangeFindText {
                result: id(1),
                target: id(2),
                text: id(3),
                backward: id(4),
                ignore_case: id(5),
            },
            words(&[0x271E_0108, 1, 2, 3, 4, 5]),
        ),
        (
            I::TextRangeGetAttributeValue {
                result: id(1),
                target: id(2),
                attribute: id(3),
            },
            words(&[0x271E_0109, 1, 2, 3]),
        ),
        (
            I::TextRangeGetBoundingRectangles {
                result: id(1),
                target: id(2),
            },
            words(&[0x271E_010A, 1, 2]),
        ),
        (
            I::TextRangeGetEnclosingElement {
                result: id(1),
                target: id(2),
            },
            words(&[0x271E_010B, 1, 2]),
        ),
        (
            I::TextRangeGetText {
                result: id(1),
                target: id(2),
                max_length: id(3),
            },
            words(&[0x271E_010C, 1, 2, 3]),
        ),
        (
            I::TextRangeMove {
                result: id(1),
                target: id(2),
                unit: id(3),
                count: id(4),
            },
            words(&[0x271E_010D, 1, 2, 3, 4]),
        ),
        (
            I::TextRangeMoveEndpointByUnit {
                result: id(1),
                target: id(2),
                endpoint: id(3),
                unit: id(4),
                count: id(5),
            },
            words(&[0x271E_010E, 1, 2, 3, 4, 5]),
        ),
        (
            I::TextRangeMoveEndpointByRange {
                target: id(1),
                endpoint: id(2),
                other: id(3),
                other_endpoint: id(4),
            },
            words(&[0x271E_010F, 1, 2, 3, 4]),
        ),
        (
            I::TextRangeSelect { target: id(1) },
            words(&[0x271E_0110, 1]),
        ),
        (
            I::TextRangeAddToSelection { target: id(1) },
            words(&[0x271E_0111, 1]),
        ),
        (
            I::TextRangeRemoveFromSelection { target: id(1) },
            words(&[0x271E_0112, 1]),
        ),
        (
            I::TextRangeScrollIntoView {
                target: id(1),
                align_to_top: id(2),
            },
            words(&[0x271E_0113, 1, 2]),
        ),
        (
            I::TextRangeGetChildren {
                result: id(1),
                target: id(2),
            },
            words(&[0x271E_0114, 1, 2]),
        ),
        (
            I::TextRangeShowContextMenu { target: id(1) },
            words(&[0x271E_0115, 1]),
        ),
    ];

    // The instructions with parameters that are not 32-bit words.
    let mut new_bool = words(&[0x1F, 1]);
    new_bool.push(1);
    table.push((
        I::NewBool {
            result: id(1),
            value: true,
        },
        new_bool,
    ));
    let mut new_double = words(&[0x20, 1]);
    new_double.extend_from_slice(&[0, 0, 0, 0, 0, 0, 0xF8, 0x3F]); // 1.5
    table.push((
        I::NewDouble {
            result: id(1),
            value: 1.5,
        },
        new_double,
    ));
    let mut new_char = words(&[0x21, 1]);
    new_char.extend_from_slice(&[0x41, 0]);
    table.push((
        I::NewChar {
            result: id(1),
            value: 0x41,
        },
        new_char,
    ));
    // The length counts the terminating null, which follows the text.
    let mut new_string = words(&[0x22, 1, 3]);
    new_string.extend_from_slice(&[b'h', 0, b'i', 0, 0, 0]);
    table.push((
        I::NewString {
            result: id(1),
            value: "hi".to_owned(),
        },
        new_string,
    ));
    let mut new_point = words(&[0x23, 1]);
    new_point.extend_from_slice(&1.0f64.to_le_bytes());
    new_point.extend_from_slice(&2.0f64.to_le_bytes());
    table.push((
        I::NewPoint {
            result: id(1),
            x: 1.0,
            y: 2.0,
        },
        new_point,
    ));
    let mut new_rect = words(&[0x24, 1]);
    for part in [1.0f64, 2.0, 3.0, 4.0] {
        new_rect.extend_from_slice(&part.to_le_bytes());
    }
    table.push((
        I::NewRect {
            result: id(1),
            left: 1.0,
            top: 2.0,
            width: 3.0,
            height: 4.0,
        },
        new_rect,
    ));
    // A GUID in its in-memory layout: three little-endian fields, then
    // eight bytes in order.
    let mut new_guid = words(&[0x48, 1]);
    new_guid.extend_from_slice(&[
        0x1B, 0x92, 0xA6, 0xC3, 0x99, 0x4A, 0xF1, 0x44, 0xBC, 0xA6, 0x61, 0x18, 0x70, 0x52, 0xC4,
        0x31,
    ]);
    table.push((
        I::NewGuid {
            result: id(1),
            value: GUID::from_u128(0xC3A6_921B_4A99_44F1_BCA6_6118_7052_C431),
        },
        new_guid,
    ));

    // The text patterns.
    for (instruction, opcode) in [
        (
            I::GetTextPattern {
                result: id(1),
                target: id(2),
            },
            10014,
        ),
        (
            I::GetTextPattern2 {
                result: id(1),
                target: id(2),
            },
            10024,
        ),
        (
            I::TextPatternGetSelection {
                result: id(1),
                target: id(2),
            },
            (10014 << 10) | 5,
        ),
        (
            I::TextPatternGetVisibleRanges {
                result: id(1),
                target: id(2),
            },
            (10014 << 10) | 6,
        ),
        (
            I::TextPatternGetDocumentRange {
                result: id(1),
                target: id(2),
            },
            (10014 << 10) | 7,
        ),
    ] {
        table.push((instruction, words(&[opcode, 1, 2])));
    }
    table.push((
        I::TextPatternRangeFromChild {
            result: id(1),
            target: id(2),
            child: id(3),
        },
        words(&[(10014 << 10) | 4, 1, 2, 3]),
    ));
    table.push((
        I::TextPattern2GetCaretRange {
            result: id(1),
            target: id(2),
            is_active: id(3),
        },
        words(&[(10024 << 10) | 0xA, 1, 2, 3]),
    ));

    // The type tests share one layout.
    for (test, opcode) in [
        (TypeTest::Null, 0x3A),
        (TypeTest::NotSupported, 0x3B),
        (TypeTest::MixedAttribute, 0x3C),
        (TypeTest::Bool, 0x3D),
        (TypeTest::Int, 0x3E),
        (TypeTest::Uint, 0x3F),
        (TypeTest::Double, 0x40),
        (TypeTest::Char, 0x41),
        (TypeTest::String, 0x42),
        (TypeTest::Point, 0x43),
        (TypeTest::Rect, 0x44),
        (TypeTest::Array, 0x45),
        (TypeTest::StringMap, 0x46),
        (TypeTest::Element, 0x47),
        (TypeTest::Guid, 0x49),
        (TypeTest::CacheRequest, 0x4D),
    ] {
        table.push((
            I::Is {
                test,
                result: id(1),
                target: id(2),
            },
            words(&[opcode, 1, 2]),
        ));
    }
    table
}

#[test]
fn each_instruction_encodes_to_its_exact_bytes() {
    for (instruction, expected) in table() {
        assert_eq!(encoded(&instruction), expected, "{instruction:?}");
    }
}

#[test]
fn the_tests_cover_every_opcode() {
    let covered: BTreeSet<Opcode> = table()
        .iter()
        .map(|(instruction, _)| instruction.opcode())
        .collect();
    let all: BTreeSet<Opcode> = Opcode::ALL.into_iter().collect();
    assert_eq!(covered, all);
}
